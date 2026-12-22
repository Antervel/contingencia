#![allow(dead_code)]
// Web interface (Epic 4, ticket E4-10): routes, sessions, authentication and the
// security headers of the admin interface.
//
// Secure first: the router is built from one table of routes, each in the
// public or the protected group. The protected group has one guard, applied
// at the group level, that requires a valid session and, for every request
// that is not a plain read, the session's token; a page cannot be added to
// the protected group and be forgotten unprotected. Every response gets the
// security headers; every request is limited in size, time and number, and
// logged without its body, cookies, tokens or query values.

pub mod bulk;
pub mod domains;
pub mod mailboxes;
pub mod pages;
pub mod runner;
pub mod session;
pub mod settings;
pub mod setup;
pub mod statuspage;
pub mod throttle;

use askama::Template;
use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Form, Query, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{on, MethodFilter, MethodRouter};
use axum::{Extension, Router};
use pages::{ErrorPage, HomePage, LoginPage, VERSION};
use session::{random_token, Sessions, SESSION_COOKIE};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use throttle::{Decision, Throttle, ThrottleConfig};
use tokio::sync::Semaphore;
use tracing::{error, info, warn};

/// The cookie of the token that protects the login and setup forms, which
/// are posted before a session exists (double submit: the form field must
/// equal the cookie).
pub const PRE_COOKIE: &str = "contingency_pre";

/// The largest body of the bulk edit route (the list, urlencoded).
pub const BULK_BODY_LIMIT: usize = 3 * bulk::MAX_BYTES;

/// The header that carries the session token in a script-driven request.
pub const TOKEN_HEADER: &str = "x-csrf-token";

/// The settings of the web layer, with their defaults (recorded in
/// FINDINGS-E4.md).
#[derive(Debug, Clone)]
pub struct WebConfig {
    /// The absolute limit of a session (the epic's open decision: 8 hours).
    pub session_absolute: Duration,
    /// The idle limit of a session (30 minutes).
    pub session_idle: Duration,
    /// Mark the cookies Secure: off by default, because the interface is
    /// plain HTTP on the internal network; on once a TLS terminator is put
    /// in front.
    pub cookie_secure: bool,
    /// The login throttle.
    pub throttle: ThrottleConfig,
    /// Addresses of trusted proxies: only from these is X-Forwarded-For
    /// believed. None by default (the interface is not behind a proxy).
    pub trusted_proxies: Vec<IpAddr>,
    /// The largest request body (the bulk edit routes ask for more, E4-13).
    pub body_limit: usize,
    /// The largest total size of the request headers.
    pub header_limit: usize,
    /// The longest a request may take.
    pub request_timeout: Duration,
    /// The most requests handled at once.
    pub max_concurrent: usize,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            session_absolute: Duration::from_secs(8 * 3600),
            session_idle: Duration::from_secs(30 * 60),
            cookie_secure: false,
            throttle: ThrottleConfig::default(),
            trusted_proxies: Vec::new(),
            body_limit: 64 * 1024,
            header_limit: 16 * 1024,
            // Long enough for an apply at the scale target (TOTAL_TIMEOUT).
            request_timeout: Duration::from_secs(150),
            max_concurrent: 32,
        }
    }
}

/// The state of the web layer.
pub struct AppState {
    pub config: WebConfig,
    /// The config volume (settings.toml holds the administrator's hash).
    pub data_dir: PathBuf,
    pub sessions: Sessions,
    pub throttle: Throttle,
    connections: Arc<Semaphore>,
    /// The keys volume (the key status of each domain).
    pub keys_dir: PathBuf,
    /// Changes waiting for their confirmation, by session (ticket E4-12): the
    /// new state and the passwords stay on the server, never in a page.
    pub pending: std::sync::Mutex<std::collections::HashMap<String, domains::Pending>>,
    /// A generated password to show once on the next result page, by session.
    pub reveal:
        std::sync::Mutex<std::collections::HashMap<String, (String, crate::secrets::Secret)>>,
    /// Bulk previews waiting for their confirmation, by one-time token.
    pub previews: std::sync::Mutex<std::collections::HashMap<String, mailboxes::Preview>>,
    /// The status the background work publishes (the process-wide one; a
    /// private one in tests).
    pub status: crate::status::Handle,
    /// The last snapshot of the containers, shared by every status page.
    pub status_cache: tokio::sync::Mutex<Option<(Instant, Result<statuspage::Snapshot, String>)>>,
    /// The name of the internal domain L (set at install time).
    pub internal_domain: String,
    /// Runs the apply pipeline (the real containers, or the fake in tests).
    pub runner: runner::Runner,
    /// The one-time setup code (ticket E4-11), while no administrator exists.
    pub setup: std::sync::Mutex<setup::SetupGuard>,
    /// Tests set this instead of holding the process-wide apply lock.
    #[cfg(test)]
    pub test_busy: std::sync::atomic::AtomicBool,
}

pub type Shared = Arc<AppState>;

impl AppState {
    /// A state with no way to reach the containers (tests of the web layer
    /// alone).
    pub fn new(config: WebConfig, data_dir: PathBuf) -> Shared {
        let unreachable: runner::Runner =
            Arc::new(|_| Box::pin(async { Err("no containers in this test".to_string()) }));
        let keys_dir = data_dir.join("keys");
        Self::build(
            config,
            data_dir,
            keys_dir,
            "copies.invalid".to_string(),
            unreachable,
        )
    }

    pub fn build(
        config: WebConfig,
        data_dir: PathBuf,
        keys_dir: PathBuf,
        internal_domain: String,
        runner: runner::Runner,
    ) -> Shared {
        let setup = setup::SetupGuard::new(data_dir.join("settings.toml").exists());
        Arc::new(Self {
            sessions: Sessions::new(config.session_absolute, config.session_idle),
            throttle: Throttle::new(config.throttle.clone()),
            connections: Arc::new(Semaphore::new(config.max_concurrent)),
            config,
            data_dir,
            keys_dir,
            pending: std::sync::Mutex::new(std::collections::HashMap::new()),
            reveal: std::sync::Mutex::new(std::collections::HashMap::new()),
            previews: std::sync::Mutex::new(std::collections::HashMap::new()),
            status_cache: tokio::sync::Mutex::new(None),
            #[cfg(not(test))]
            status: crate::status::global(),
            #[cfg(test)]
            status: Arc::new(tokio::sync::Mutex::new(crate::status::Status::default())),
            internal_domain,
            runner,
            setup: std::sync::Mutex::new(setup),
            #[cfg(test)]
            test_busy: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// An apply is running now (the pages say so instead of queueing a
    /// change silently).
    pub fn pipeline_busy(&self) -> bool {
        #[cfg(test)]
        return self.test_busy.load(std::sync::atomic::Ordering::SeqCst);
        #[cfg(not(test))]
        crate::apply::exec::lock::busy()
    }

    /// The administrator exists once the setup wrote the settings file.
    pub fn admin_exists(&self) -> bool {
        self.data_dir.join("settings.toml").exists()
    }

    /// The administrator's password hash, if the settings can be read.
    fn admin_hash(&self) -> Option<String> {
        crate::state::Settings::read(&self.data_dir.join("settings.toml"))
            .ok()
            .map(|s| s.admin_password_hash)
    }

    fn cookie(&self, name: &str, value: &str, path: &str, max_age: Option<u64>) -> HeaderValue {
        let mut cookie = format!("{name}={value}; Path={path}; HttpOnly; SameSite=Strict");
        if let Some(age) = max_age {
            cookie.push_str(&format!("; Max-Age={age}"));
        }
        if self.config.cookie_secure {
            cookie.push_str("; Secure");
        }
        HeaderValue::from_str(&cookie).expect("cookie values are hex")
    }
}

/// The group of a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// Reachable without a session.
    Public,
    /// Behind the session guard and the token check.
    Protected,
}

/// One route of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteSpec {
    pub method: &'static str,
    pub path: &'static str,
    pub group: Group,
}

const fn route(method: &'static str, path: &'static str, group: Group) -> RouteSpec {
    RouteSpec {
        method,
        path,
        group,
    }
}

/// Every route of the interface. The router is built from this table, so
/// a route exists only with its group.
pub const ROUTES: &[RouteSpec] = &[
    route("GET", "/healthz", Group::Public),
    route("GET", "/static/style.css", Group::Public),
    route("GET", "/static/htmx.min.js", Group::Public),
    route("GET", "/login", Group::Public),
    route("POST", "/login", Group::Public),
    route("GET", "/setup", Group::Public),
    route("POST", "/setup", Group::Public),
    route("GET", "/", Group::Protected),
    route("POST", "/logout", Group::Protected),
    route("GET", "/settings", Group::Protected),
    route("POST", "/settings", Group::Protected),
    route("POST", "/settings/password", Group::Protected),
    route("GET", "/domains", Group::Protected),
    route("GET", "/domains/view", Group::Protected),
    route("GET", "/domains/new", Group::Protected),
    route("POST", "/domains/new", Group::Protected),
    route("POST", "/domains/enable", Group::Protected),
    route("POST", "/domains/catch-all", Group::Protected),
    route("GET", "/domains/delete", Group::Protected),
    route("POST", "/domains/delete", Group::Protected),
    route("POST", "/domains/new-key", Group::Protected),
    route("POST", "/confirm", Group::Protected),
    route("GET", "/result", Group::Protected),
    route("GET", "/mailboxes", Group::Protected),
    route("POST", "/mailboxes/add", Group::Protected),
    route("POST", "/mailboxes/password", Group::Protected),
    route("POST", "/mailboxes/delete", Group::Protected),
    route("GET", "/mailboxes/bulk", Group::Protected),
    route("POST", "/mailboxes/bulk", Group::Protected),
    route("POST", "/mailboxes/bulk/confirm", Group::Protected),
    route("GET", "/status", Group::Protected),
    route("GET", "/status/banner", Group::Protected),
    route("GET", "/status/logs", Group::Protected),
    route("POST", "/status/flush", Group::Protected),
    route("POST", "/status/reapply", Group::Protected),
    route("POST", "/status/check", Group::Protected),
];

/// The handler of a route of the table.
fn handler(spec: &RouteSpec) -> MethodRouter<Shared> {
    let filter = match spec.method {
        "GET" => MethodFilter::GET,
        "POST" => MethodFilter::POST,
        other => panic!("route method {other} is not handled"),
    };
    match (spec.method, spec.path) {
        ("GET", "/healthz") => on(filter, healthz),
        ("GET", "/static/style.css") => on(filter, style),
        ("GET", "/static/htmx.min.js") => on(filter, htmx),
        ("GET", "/login") => on(filter, login_page),
        ("POST", "/login") => on(filter, login),
        ("GET", "/setup") => on(filter, setup::page),
        ("POST", "/setup") => on(filter, setup::submit),
        ("GET", "/") => on(filter, home),
        ("POST", "/logout") => on(filter, logout),
        ("GET", "/settings") => on(filter, settings::show),
        ("POST", "/settings") => on(filter, settings::save),
        ("POST", "/settings/password") => on(filter, settings::change_password),
        ("GET", "/domains") => on(filter, domains::list),
        ("GET", "/domains/view") => on(filter, domains::view),
        ("GET", "/domains/new") => on(filter, domains::new_form),
        ("POST", "/domains/new") => on(filter, domains::new_submit),
        ("POST", "/domains/enable") => on(filter, domains::enable),
        ("POST", "/domains/catch-all") => on(filter, domains::catch_all),
        ("GET", "/domains/delete") => on(filter, domains::delete_page),
        ("POST", "/domains/delete") => on(filter, domains::delete),
        ("POST", "/domains/new-key") => on(filter, domains::new_key),
        ("POST", "/confirm") => on(filter, domains::confirmed),
        ("GET", "/result") => on(filter, domains::result),
        ("GET", "/mailboxes") => on(filter, mailboxes::list),
        ("POST", "/mailboxes/add") => on(filter, mailboxes::add),
        ("POST", "/mailboxes/password") => on(filter, mailboxes::change_password),
        ("POST", "/mailboxes/delete") => on(filter, mailboxes::delete),
        ("GET", "/mailboxes/bulk") => on(filter, mailboxes::bulk_page),
        // The bulk list asks for a larger body (ticket E4-13), explicitly.
        ("POST", "/mailboxes/bulk") => {
            on(filter, mailboxes::bulk_preview).layer(DefaultBodyLimit::max(BULK_BODY_LIMIT))
        }
        ("POST", "/mailboxes/bulk/confirm") => on(filter, mailboxes::bulk_confirm),
        ("GET", "/status") => on(filter, statuspage::show),
        ("GET", "/status/banner") => on(filter, statuspage::banner),
        ("GET", "/status/logs") => on(filter, statuspage::logs),
        ("POST", "/status/flush") => on(filter, statuspage::flush),
        ("POST", "/status/reapply") => on(filter, statuspage::reapply),
        ("POST", "/status/check") => on(filter, statuspage::check),
        #[cfg(test)]
        ("GET", "/test/fail") => on(filter, tests::fail),
        #[cfg(test)]
        ("POST", "/test/change") => on(filter, tests::change),
        #[cfg(test)]
        ("GET", "/test/slow") => on(filter, tests::slow),
        (method, path) => panic!("route {method} {path} has no handler"),
    }
}

/// The router of the interface.
pub fn router(state: Shared) -> Router {
    router_with(state, ROUTES)
}

fn router_with(state: Shared, routes: &[RouteSpec]) -> Router {
    let mut public: Router<Shared> = Router::new();
    let mut protected: Router<Shared> = Router::new();
    let mut paths: Vec<(&str, Group)> = Vec::new();
    for spec in routes {
        if !paths.contains(&(spec.path, spec.group)) {
            paths.push((spec.path, spec.group));
        }
    }
    for (path, group) in paths {
        let mut methods: Option<MethodRouter<Shared>> = None;
        for spec in routes.iter().filter(|s| s.path == path) {
            let h = handler(spec);
            methods = Some(match methods {
                Some(m) => m.merge(h),
                None => h,
            });
        }
        let methods = methods.expect("a path has a method");
        match group {
            Group::Public => public = public.route(path, methods),
            Group::Protected => protected = protected.route(path, methods),
        }
    }
    let protected = protected.route_layer(middleware::from_fn_with_state(state.clone(), guard));
    public
        .merge(protected)
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            first_run_guard,
        ))
        .layer(middleware::from_fn(security_headers))
        .layer(DefaultBodyLimit::max(state.config.body_limit))
        .layer(middleware::from_fn_with_state(state.clone(), limits))
        .layer(middleware::from_fn(log_requests))
        .with_state(state)
}

// ---- Errors ---------------------------------------------------------------

/// An unexpected failure: the page shows a generic text and a short error
/// code; the log has the code with the technical detail (ticket E4-10,
/// step 9).
pub struct AppError(pub anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let code = random_token()[..8].to_string();
        error!(code = %code, error = %self.0, "request failed");
        page(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorPage::server_error(code),
        )
    }
}

/// Render a page; a template failure is a server error with a code.
fn page<T: Template>(status: StatusCode, template: T) -> Response {
    match template.render() {
        Ok(html) => (
            status,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => {
            let code = random_token()[..8].to_string();
            error!(code = %code, error = %e, "page rendering failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                format!("Something went wrong (error code {code})."),
            )
                .into_response()
        }
    }
}

async fn not_found() -> Response {
    page(StatusCode::NOT_FOUND, ErrorPage::not_found())
}

fn forbidden() -> Response {
    page(StatusCode::FORBIDDEN, ErrorPage::forbidden())
}

// ---- Public handlers ------------------------------------------------------

/// The health route (ticket E5-02): `ok` only when every generated file the
/// mail services read exists and the state files, where present, are valid.
/// Otherwise 503, still without details (the status page says why).
async fn healthz(State(state): State<Shared>) -> Response {
    let data_dir = state.data_dir.clone();
    let healthy = tokio::task::spawn_blocking(move || {
        crate::apply::bootstrap::missing_files(&data_dir).is_empty()
            && state_file_ok(&data_dir.join("settings.toml"), |p| {
                crate::state::Settings::read(p).is_ok()
            })
            && state_file_ok(&data_dir.join("mail.toml"), |p| {
                crate::state::Mail::read(p).is_ok()
            })
    })
    .await
    .unwrap_or(false);
    if healthy {
        "ok".into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable").into_response()
    }
}

/// A state file is fine if it is absent (before the setup page) or valid.
fn state_file_ok(path: &std::path::Path, valid: impl Fn(&std::path::Path) -> bool) -> bool {
    !path.exists() || valid(path)
}

async fn style() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../../static/style.css"),
    )
        .into_response()
}

async fn htmx() -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static/htmx.min.js"),
    )
        .into_response()
}

#[derive(serde::Deserialize)]
struct NextQuery {
    next: Option<String>,
}

/// A return address after login: a local path only (a full or
/// protocol-relative address is ignored, to prevent redirects to other
/// sites).
fn local_path(next: Option<&str>) -> String {
    match next {
        Some(p) if p.starts_with('/') && !p.starts_with("//") && !p.contains('\\') => p.to_string(),
        _ => "/".to_string(),
    }
}

async fn login_page(
    State(state): State<Shared>,
    Query(query): Query<NextQuery>,
    request: Request,
) -> Response {
    if session_of(&state, &request).is_some() {
        return Redirect::to("/").into_response();
    }
    login_form(
        &state,
        local_path(query.next.as_deref()),
        false,
        StatusCode::OK,
    )
}

/// The login form, with a fresh pre-session token.
fn login_form(state: &AppState, next: String, failed: bool, status: StatusCode) -> Response {
    let token = random_token();
    let mut response = page(
        status,
        LoginPage {
            signed_in: false,
            csrf: token.clone(),
            messages: Vec::new(),
            version: VERSION,
            next,
            failed,
        },
    );
    response.headers_mut().append(
        header::SET_COOKIE,
        state.cookie(PRE_COOKIE, &token, "/", None),
    );
    response
}

#[derive(serde::Deserialize)]
struct LoginForm {
    csrf: String,
    next: Option<String>,
    password: String,
}

async fn login(
    State(state): State<Shared>,
    connect: Option<ConnectInfo<SocketAddr>>,
    request: Request,
) -> Response {
    let address = client_address(&state, connect.map(|c| c.0), &request);
    let pre = cookie(&request, PRE_COOKIE);
    let Ok(Form(form)) = Form::<LoginForm>::from_request(request, &state).await else {
        return forbidden();
    };
    if pre.as_deref().map(|p| tokens_equal(p, &form.csrf)) != Some(true) {
        warn!("login refused: missing or wrong form token");
        return forbidden();
    }
    let next = local_path(form.next.as_deref());
    match state.throttle.decide(address) {
        Decision::Refuse => {
            return login_form(&state, next, true, StatusCode::UNAUTHORIZED);
        }
        Decision::Wait(delay) => tokio::time::sleep(delay).await,
    }
    // Constant-time check (E4-03); with no administrator, a dummy hash
    // answers in the same time.
    let hash = crate::secrets::admin_hash_or_dummy(state.admin_hash());
    let secret = crate::secrets::Secret::new(form.password);
    if !crate::secrets::verify_admin_password(secret.as_password(), &hash) {
        state.throttle.failure(address);
        return login_form(&state, next, true, StatusCode::UNAUTHORIZED);
    }
    state.throttle.success(address);
    let (id, _) = state.sessions.create();
    let mut response = Redirect::to(&next).into_response();
    let headers = response.headers_mut();
    headers.append(
        header::SET_COOKIE,
        state.cookie(SESSION_COOKIE, &id, "/", None),
    );
    headers.append(
        header::SET_COOKIE,
        state.cookie(PRE_COOKIE, "", "/", Some(0)),
    );
    response
}

// ---- Protected handlers ---------------------------------------------------

/// The session of a request that passed the guard.
#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub id: String,
    pub csrf: String,
}

async fn home(Extension(session): Extension<SessionInfo>) -> Response {
    page(
        StatusCode::OK,
        HomePage {
            signed_in: true,
            csrf: session.csrf,
            messages: Vec::new(),
            version: VERSION,
        },
    )
}

async fn logout(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    state.sessions.destroy(&session.id);
    let mut response = Redirect::to("/login").into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        state.cookie(SESSION_COOKIE, "", "/", Some(0)),
    );
    response
}

// ---- Middleware -----------------------------------------------------------

use axum::extract::FromRequest;

/// A read never changes anything (ticket E4-10, step 5).
fn is_read(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
}

/// The value of a cookie of a request.
fn cookie(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.to_string())
}

fn session_of(state: &AppState, request: &Request) -> Option<SessionInfo> {
    let id = cookie(request, SESSION_COOKIE)?;
    let session = state.sessions.get(&id)?;
    Some(SessionInfo {
        id,
        csrf: session.csrf,
    })
}

/// Compare two tokens in constant time.
fn tokens_equal(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The guard of the protected group: a valid session, and for a request
/// that is not a read, the session's token (form field or header).
async fn guard(State(state): State<Shared>, request: Request, next: Next) -> Response {
    let Some(session) = session_of(&state, &request) else {
        if !is_read(request.method()) {
            return forbidden();
        }
        let path = request.uri().path().to_string();
        let target = format!("/login?next={}", percent_encode_path(&path));
        return Redirect::to(&target).into_response();
    };
    let mut request = request;
    if !is_read(request.method()) {
        let header_token = request
            .headers()
            .get(TOKEN_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let (parts, body) = request.into_parts();
        let limit = if parts.uri.path() == "/mailboxes/bulk" {
            BULK_BODY_LIMIT
        } else {
            state.config.body_limit
        };
        let Ok(bytes) = axum::body::to_bytes(body, limit).await else {
            return page(StatusCode::PAYLOAD_TOO_LARGE, ErrorPage::too_many());
        };
        let form_token = form_field(&bytes, "csrf");
        let token = header_token.or(form_token);
        if token.as_deref().map(|t| tokens_equal(t, &session.csrf)) != Some(true) {
            warn!(path = %parts.uri.path(), "request refused: missing or wrong token");
            return forbidden();
        }
        request = Request::from_parts(parts, Body::from(bytes));
    }
    request.extensions_mut().insert(session);
    next.run(request).await
}

/// A field of an urlencoded form body (the token is hex, so it needs no
/// decoding).
fn form_field(body: &[u8], name: &str) -> Option<String> {
    std::str::from_utf8(body)
        .ok()?
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.to_string())
}

/// A path for the return address: kept to the safe characters.
fn percent_encode_path(path: &str) -> String {
    path.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "/-_.".contains(*c))
        .collect()
}

/// The first-run guard (ticket E4-10, step 10): with no administrator,
/// only the setup page, the static files and the health route answer;
/// once the administrator exists, the setup page is gone.
async fn first_run_guard(State(state): State<Shared>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let open = path == "/setup" || path == "/healthz" || path.starts_with("/static/");
    if state.admin_exists() {
        if path == "/setup" {
            return not_found().await;
        }
    } else if !open {
        return Redirect::to("/setup").into_response();
    }
    next.run(request).await
}

/// The security headers of every response (ticket E4-10, step 7).
async fn security_headers(request: Request, next: Next) -> Response {
    let is_static = request.uri().path().starts_with("/static/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
             connect-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static(
            "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()",
        ),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if is_static {
            "public, max-age=3600"
        } else {
            "no-store"
        }),
    );
    response
}

/// The request limits (ticket E4-10, step 8): requests handled at once,
/// the total size of the headers, the time a request may take. (The body
/// size is limited by DefaultBodyLimit and by the guard.)
async fn limits(State(state): State<Shared>, request: Request, next: Next) -> Response {
    let Ok(_permit) = state.connections.clone().try_acquire_owned() else {
        return page(StatusCode::SERVICE_UNAVAILABLE, ErrorPage::too_many());
    };
    let header_bytes: usize = request
        .headers()
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len())
        .sum();
    if header_bytes > state.config.header_limit {
        return page(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            ErrorPage::too_many(),
        );
    }
    match tokio::time::timeout(state.config.request_timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_) => page(StatusCode::REQUEST_TIMEOUT, ErrorPage::too_many()),
    }
}

/// The request log (ticket E4-10, step 12): method, path without the
/// query, status, duration, a marker of the session. Never a body, a
/// cookie, a token or a password.
async fn log_requests(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let marker = cookie(&request, SESSION_COOKIE)
        .map(|id| Sessions::marker(&id))
        .unwrap_or_else(|| "-".to_string());
    let start = Instant::now();
    let response = next.run(request).await;
    let line = format!(
        "request method={method} path={path} status={} ms={} session={marker}",
        response.status().as_u16(),
        start.elapsed().as_millis()
    );
    #[cfg(test)]
    tests::LOGGED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(line.clone());
    // The container health check asks every few seconds (ticket E5-02): a
    // healthy answer is not worth a log line; an unhealthy one is.
    if path == "/healthz" && response.status().is_success() {
        tracing::debug!("{line}");
    } else {
        info!("{line}");
    }
    response
}

/// The client's address: the connection's peer; X-Forwarded-For only when
/// the peer is a trusted proxy.
fn client_address(state: &AppState, peer: Option<SocketAddr>, request: &Request) -> IpAddr {
    let peer = peer.map(|p| p.ip()).unwrap_or(IpAddr::from([127, 0, 0, 1]));
    if state.config.trusted_proxies.contains(&peer) {
        if let Some(forwarded) = request
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse().ok())
        {
            return forwarded;
        }
    }
    peer
}

#[cfg(test)]
mod tests;
