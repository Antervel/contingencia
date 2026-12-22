// Tests of the web foundation (ticket E4-10).

use super::*;
use axum::body::to_bytes;
use axum::http::Request as HttpRequest;
use tower::ServiceExt;

const ADMIN_PASSWORD: &str = "test-admin-password-1";

/// The routes of the tests: the real table, plus routes that exist only
/// in tests (a failing handler, a state-changing handler, a slow one).
fn test_routes() -> Vec<RouteSpec> {
    let mut routes = ROUTES.to_vec();
    routes.push(route("GET", "/test/fail", Group::Protected));
    routes.push(route("POST", "/test/change", Group::Protected));
    routes.push(route("GET", "/test/slow", Group::Public));
    routes
}

pub(super) async fn fail() -> Result<Response, AppError> {
    Err(anyhow::anyhow!("secret-detail /var/internal/path failed").into())
}

pub(super) async fn change() -> &'static str {
    "changed"
}

pub(super) async fn slow() -> &'static str {
    tokio::time::sleep(Duration::from_millis(300)).await;
    "slow"
}

/// A data folder with an administrator (or none).
fn data_dir(name: &str, admin: bool) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("web-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if admin {
        let mut settings = crate::apply::plan::testutil::base_settings();
        settings.admin_password_hash = crate::secrets::hash_admin_password(ADMIN_PASSWORD).unwrap();
        settings.write_file(&dir.join("settings.toml")).unwrap();
        crate::state::Mail::default()
            .write_file(&dir.join("mail.toml"), &settings)
            .unwrap();
    }
    dir
}

fn quick_config() -> WebConfig {
    WebConfig {
        throttle: ThrottleConfig {
            base_delay: Duration::from_millis(20),
            max_delay: Duration::from_millis(100),
            refusal: Duration::from_millis(300),
            ..ThrottleConfig::default()
        },
        request_timeout: Duration::from_millis(150),
        ..WebConfig::default()
    }
}

fn app(name: &str, admin: bool) -> (Router, Shared) {
    let state = AppState::new(quick_config(), data_dir(name, admin));
    (router_with(state.clone(), &test_routes()), state)
}

async fn send(app: &Router, request: HttpRequest<Body>) -> Response {
    app.clone().oneshot(request).await.unwrap()
}

fn get(path: &str, cookies: &str) -> HttpRequest<Body> {
    HttpRequest::get(path)
        .header(header::COOKIE, cookies)
        .body(Body::empty())
        .unwrap()
}

fn post(path: &str, cookies: &str, body: &str) -> HttpRequest<Body> {
    HttpRequest::post(path)
        .header(header::COOKIE, cookies)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn text(response: Response) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

fn location(response: &Response) -> String {
    response
        .headers()
        .get(header::LOCATION)
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default()
}

/// The value a response sets for a cookie.
fn set_cookie(response: &Response, name: &str) -> Option<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| v.strip_prefix(&format!("{name}=")))
        .map(|v| v.split(';').next().unwrap().to_string())
}

/// Log in through the form; returns the session identifier.
async fn log_in(app: &Router) -> String {
    let form = send(app, get("/login", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let response = send(
        app,
        post(
            "/login",
            &format!("{PRE_COOKIE}={pre}"),
            &format!("csrf={pre}&next=%2F&password={ADMIN_PASSWORD}"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER, "login failed");
    set_cookie(&response, SESSION_COOKIE).expect("a session cookie")
}

fn token_of(state: &AppState, id: &str) -> String {
    state.sessions.get(id).unwrap().csrf
}

// ---- web::routes_guard ----------------------------------------------------

/// Every route of the table, without a session and with one (A9 part):
/// without one, only the public routes answer; with one, every protected
/// route answers; a state-changing route refuses a forged token.
#[tokio::test]
async fn routes_guard_every_route_with_and_without_a_session() {
    let (app, state) = app("guard", true);
    for spec in test_routes() {
        let request = match spec.method {
            "GET" => get(spec.path, ""),
            _ => post(spec.path, "", "csrf=forged"),
        };
        let response = send(&app, request).await;
        match spec.group {
            Group::Public => assert!(
                !location(&response).starts_with("/login?"),
                "{} {} is public but asks for a login",
                spec.method,
                spec.path
            ),
            Group::Protected => assert!(
                response.status() == StatusCode::FORBIDDEN
                    || location(&response).starts_with("/login?next="),
                "{} {} answered without a session: {}",
                spec.method,
                spec.path,
                response.status()
            ),
        }
    }
    let id = log_in(&app).await;
    let token = token_of(&state, &id);
    let cookies = format!("{SESSION_COOKIE}={id}");
    for spec in test_routes().into_iter().filter(|s| s.method != "GET") {
        let forged = send(&app, post(spec.path, &cookies, "csrf=0000")).await;
        if spec.group == Group::Protected {
            assert_eq!(
                forged.status(),
                StatusCode::FORBIDDEN,
                "{} {} accepted a forged token",
                spec.method,
                spec.path
            );
            let missing = send(&app, post(spec.path, &cookies, "")).await;
            assert_eq!(missing.status(), StatusCode::FORBIDDEN);
        }
    }
    let ok = send(
        &app,
        post("/test/change", &cookies, &format!("csrf={token}")),
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    // The token in the header (a script-driven request) works too.
    let with_header = HttpRequest::post("/test/change")
        .header(header::COOKIE, &cookies)
        .header(TOKEN_HEADER, &token)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, with_header).await.status(), StatusCode::OK);
    for spec in test_routes()
        .into_iter()
        .filter(|s| s.group == Group::Protected && s.method == "GET" && s.path != "/test/fail")
    {
        // With a session the guard lets every protected page through (a
        // page that needs a parameter may then answer 400 or 404).
        let response = send(&app, get(spec.path, &cookies)).await;
        assert!(
            response.status() != StatusCode::FORBIDDEN
                && !location(&response).starts_with("/login"),
            "GET {} refused a valid session: {}",
            spec.path,
            response.status()
        );
    }
}

/// A read never changes anything: every GET route, twice, leaves the
/// data folder and the sessions as they were.
#[tokio::test]
async fn reads_change_nothing() {
    let (app, state) = app("reads", true);
    let id = log_in(&app).await;
    let files = |dir: &PathBuf| -> Vec<(PathBuf, Vec<u8>)> {
        let mut out: Vec<_> = crate::apply::exec::pipeline::walk_files(dir)
            .into_iter()
            .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
            .collect();
        out.sort();
        out
    };
    let before = files(&state.data_dir);
    for spec in test_routes().into_iter().filter(|s| s.method == "GET") {
        for _ in 0..2 {
            send(&app, get(spec.path, &format!("{SESSION_COOKIE}={id}"))).await;
        }
    }
    assert_eq!(files(&state.data_dir), before);
    assert!(
        state.sessions.get(&id).is_some(),
        "a read ended the session"
    );
}

// ---- web::session -----------------------------------------------------------

#[tokio::test]
async fn session_new_identifier_at_login_and_none_after_logout() {
    let (app, state) = app("session", true);
    // A session identifier planted before the login is not reused.
    let planted = "a".repeat(64);
    let form = send(&app, get("/login", &format!("{SESSION_COOKIE}={planted}"))).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let response = send(
        &app,
        post(
            "/login",
            &format!("{SESSION_COOKIE}={planted}; {PRE_COOKIE}={pre}"),
            &format!("csrf={pre}&password={ADMIN_PASSWORD}"),
        ),
    )
    .await;
    let id = set_cookie(&response, SESSION_COOKIE).unwrap();
    assert_ne!(id, planted);
    let cookie_line = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .find(|v| v.starts_with(SESSION_COOKIE))
        .unwrap();
    assert!(cookie_line.contains("HttpOnly") && cookie_line.contains("SameSite=Strict"));
    assert!(
        !cookie_line.contains("Secure"),
        "plain HTTP: not Secure by default"
    );

    // A second login gives another identifier.
    assert_ne!(log_in(&app).await, id);

    let token = token_of(&state, &id);
    let out = send(
        &app,
        post(
            "/logout",
            &format!("{SESSION_COOKIE}={id}"),
            &format!("csrf={token}"),
        ),
    )
    .await;
    assert_eq!(location(&out), "/login");
    let again = send(&app, get("/", &format!("{SESSION_COOKIE}={id}"))).await;
    assert!(
        location(&again).starts_with("/login?next="),
        "the old identifier still works"
    );
}

#[tokio::test]
async fn session_expired_returns_to_the_page_asked_for_local_only() {
    let (app, _) = app("return", true);
    let response = send(&app, get("/", "")).await;
    assert_eq!(location(&response), "/login?next=/");
    // The return address after login: local only.
    assert_eq!(local_path(Some("/domains")), "/domains");
    assert_eq!(local_path(Some("https://evil.example/")), "/");
    assert_eq!(local_path(Some("//evil.example/")), "/");
    assert_eq!(local_path(Some("/\\evil.example")), "/");
    assert_eq!(local_path(None), "/");
}

#[tokio::test]
async fn the_login_form_needs_its_token() {
    let (app, _) = app("pre-token", true);
    let response = send(
        &app,
        post("/login", "", &format!("csrf=x&password={ADMIN_PASSWORD}")),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

// ---- web::throttle ----------------------------------------------------------

/// Ten wrong passwords in a row are slowed; the right one right after
/// the slowdown works after the delay; the page says only that the login
/// failed.
#[tokio::test]
async fn throttle_slows_failures_and_the_owner_still_gets_in() {
    let (app, _) = app("throttle", true);
    let mut times = Vec::new();
    for _ in 0..10 {
        let form = send(&app, get("/login", "")).await;
        let pre = set_cookie(&form, PRE_COOKIE).unwrap();
        let start = Instant::now();
        let response = send(
            &app,
            post(
                "/login",
                &format!("{PRE_COOKIE}={pre}"),
                &format!("csrf={pre}&password=wrong-password"),
            ),
        )
        .await;
        times.push(start.elapsed());
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body = text(response).await;
        assert!(body.contains("The login failed."));
        assert!(!body.contains("attempt") && !body.contains("remaining"));
    }
    assert!(
        times[9] >= Duration::from_millis(100),
        "not slowed: {times:?}"
    );
    let start = Instant::now();
    log_in(&app).await;
    assert!(
        start.elapsed() >= Duration::from_millis(100),
        "the owner skipped the delay"
    );
}

// ---- web::headers -----------------------------------------------------------

#[tokio::test]
async fn headers_on_every_kind_of_response() {
    let (app, _) = app("headers", true);
    let id = log_in(&app).await;
    let cookies = format!("{SESSION_COOKIE}={id}");
    for (path, cookie, cache) in [
        ("/login", "", "no-store"),
        ("/", cookies.as_str(), "no-store"),
        ("/no/such/page", "", "no-store"),
        ("/static/style.css", "", "public, max-age=3600"),
    ] {
        let response = send(&app, get(path, cookie)).await;
        let h = response.headers();
        let csp = h
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'"));
        assert!(!csp.contains("unsafe-inline") && !csp.contains("unsafe-eval"));
        assert_eq!(h.get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
        assert_eq!(h.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff");
        assert_eq!(h.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
        assert!(h.get("permissions-policy").is_some());
        assert_eq!(h.get(header::CACHE_CONTROL).unwrap(), cache, "{path}");
    }
}

/// No page loads a resource from outside the service, and no page holds
/// an inline script or style (the content policy would block it).
#[test]
fn no_external_resource_and_no_inline_code() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("templates");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let content = std::fs::read_to_string(&path).unwrap();
        let name = path.display();
        for bad in [
            "http://", "https://", "//cdn", "<style", "style=", "onclick", "onload=",
        ] {
            assert!(!content.contains(bad), "{name} contains {bad}");
        }
        for (i, _) in content.match_indices("<script") {
            let tag = &content[i..content[i..].find('>').unwrap() + i];
            assert!(
                tag.contains("src=\"/static/"),
                "{name}: inline script {tag}"
            );
        }
    }
}

// ---- web::errors ------------------------------------------------------------

#[tokio::test]
async fn errors_show_a_code_and_no_internal_detail() {
    let (app, _) = app("errors", true);
    let id = log_in(&app).await;
    let response = send(&app, get("/test/fail", &format!("{SESSION_COOKIE}={id}"))).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = text(response).await;
    assert!(body.contains("error code"));
    for leak in ["secret-detail", "/var/internal", "failed"] {
        assert!(!body.contains(leak), "the error page shows {leak}");
    }
    let missing = send(&app, get("/no/such/page", "")).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

// ---- the first-run guard ----------------------------------------------------

#[tokio::test]
async fn setup_page_only_while_no_administrator_exists() {
    let (fresh, fresh_state) = app("first-run", false);
    assert_eq!(location(&send(&fresh, get("/", "")).await), "/setup");
    assert_eq!(location(&send(&fresh, get("/login", "")).await), "/setup");
    assert_eq!(
        send(&fresh, get("/setup", "")).await.status(),
        StatusCode::OK
    );
    // Healthy only once the generated files exist (ticket E5-02).
    assert_eq!(
        send(&fresh, get("/healthz", "")).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    crate::apply::bootstrap::ensure_generated(
        &fresh_state.data_dir,
        &fresh_state.keys_dir,
        "copies.invalid",
        "backup.test",
    )
    .unwrap();
    assert_eq!(
        send(&fresh, get("/healthz", "")).await.status(),
        StatusCode::OK
    );
    std::fs::write(fresh_state.data_dir.join("mail.toml"), "not = [valid").unwrap();
    assert_eq!(
        send(&fresh, get("/healthz", "")).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        send(&fresh, get("/static/style.css", "")).await.status(),
        StatusCode::OK
    );
    let (set_up, _) = app("set-up", true);
    assert_eq!(
        send(&set_up, get("/setup", "")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&set_up, post("/setup", "", "password=replace"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}

// ---- request limits ---------------------------------------------------------

#[tokio::test]
async fn request_limits_are_enforced() {
    let (app, state) = app("limits", true);
    let id = log_in(&app).await;
    let token = token_of(&state, &id);
    let big = format!("csrf={token}&x={}", "a".repeat(state.config.body_limit + 1));
    let response = send(
        &app,
        post("/test/change", &format!("{SESSION_COOKIE}={id}"), &big),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let huge_header = HttpRequest::get("/healthz")
        .header("x-filler", "b".repeat(state.config.header_limit + 1))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&app, huge_header).await.status(),
        StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE
    );

    assert_eq!(
        send(&app, get("/test/slow", "")).await.status(),
        StatusCode::REQUEST_TIMEOUT
    );

    let busy_state = AppState::new(
        WebConfig {
            max_concurrent: 0,
            ..quick_config()
        },
        data_dir("busy", true),
    );
    let busy = router_with(busy_state, &test_routes());
    assert_eq!(
        send(&busy, get("/healthz", "")).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
}

// ---- request logging --------------------------------------------------------

/// The request log lines of the tests (log_requests also writes each
/// line here in test builds).
pub(super) static LOGGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A full request log of a login, a page, a refused request and a
/// logout holds no secret: no password, no session identifier, no token,
/// no query value.
#[tokio::test]
async fn the_request_log_holds_no_secret() {
    let (app, state) = app("log", true);
    let id = log_in(&app).await;
    let token = token_of(&state, &id);
    let cookies = format!("{SESSION_COOKIE}={id}");
    send(&app, get("/?next=secret-query-value", &cookies)).await;
    send(&app, post("/test/change", &cookies, "csrf=forged")).await;
    send(&app, post("/logout", &cookies, &format!("csrf={token}"))).await;
    let log = LOGGED.lock().unwrap_or_else(|e| e.into_inner()).join("\n");
    assert!(log.contains("path=/logout"), "nothing was logged");
    for secret in [
        ADMIN_PASSWORD,
        id.as_str(),
        token.as_str(),
        "secret-query-value",
    ] {
        crate::secrets::assert_no_sentinel(&[&log], secret);
    }
}

// ---- first-run setup (ticket E4-11, part A) --------------------------------

/// An app with no administrator whose runner drives the fake control layer
/// over its own config volume.
type FakeHandle = Arc<tokio::sync::Mutex<crate::docker::fake::FakeDockerControl>>;

fn setup_app(name: &str) -> (Router, Shared) {
    let (app, state, _) = setup_app_with_control(name);
    (app, state)
}

fn setup_app_with_control(name: &str) -> (Router, Shared, FakeHandle) {
    let dir = data_dir(name, false);
    let keys = dir.join("keys");
    let mut control = crate::docker::fake::FakeDockerControl::new();
    control.use_live_volume(&dir);
    let control = Arc::new(tokio::sync::Mutex::new(control));
    let runner = runner::fake(dir.clone(), keys.clone(), control.clone());
    let config = WebConfig {
        // The reconcile may wait for the apply lock other tests hold.
        request_timeout: Duration::from_secs(120),
        ..quick_config()
    };
    let state = AppState::build(config, dir, keys, "copies.invalid".to_string(), runner);
    (router_with(state.clone(), &test_routes()), state, control)
}

fn setup_body(pre: &str, code: &str) -> String {
    format!(
        "csrf={pre}&code={code}&password=setup-password-1&password2=setup-password-1\
         &public_hostname=backup.example.test&main=main&dkim_selector=backup\
         &queue_lifetime_days=100&recipient_policy=any&submission_rate_limit=1"
    )
}

async fn post_setup(app: &Router, code: &str) -> Response {
    let form = send(app, get("/setup", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    send(
        app,
        post(
            "/setup",
            &format!("{PRE_COOKIE}={pre}"),
            &setup_body(&pre, code),
        ),
    )
    .await
}

/// A9 (setup part): without the code no administrator can be created;
/// with it, once; then the code stops working and the page is gone.
#[tokio::test]
async fn setup_needs_the_code_works_once_and_disappears() {
    let (app, state) = setup_app("setup-once");
    let code = state.setup.lock().unwrap().code().unwrap().to_string();
    let wrong = post_setup(&app, "WRONGCODE234").await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert!(!state.admin_exists());

    let done = post_setup(&app, &code).await;
    let status = done.status();
    let body = text(done).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("applied and verified"), "{body}");
    assert!(state.admin_exists());
    assert!(
        state.setup.lock().unwrap().code().is_none(),
        "the code is spent"
    );

    // The page is gone, and the code cannot replace the administrator.
    assert_eq!(
        send(&app, get("/setup", "")).await.status(),
        StatusCode::NOT_FOUND
    );
    let again = send(&app, post("/setup", "", &setup_body("x", &code))).await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
    // The administrator can log in with the setup password.
    let form = send(&app, get("/login", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let login = send(
        &app,
        post(
            "/login",
            &format!("{PRE_COOKIE}={pre}"),
            &format!("csrf={pre}&password=setup-password-1"),
        ),
    )
    .await;
    assert_eq!(login.status(), StatusCode::SEE_OTHER);
    // The live files are the render of the new (empty) state.
    let settings = crate::state::Settings::read(&state.data_dir.join("settings.toml")).unwrap();
    assert_eq!(
        settings.l_name, "copies.invalid",
        "L comes from the install"
    );
    assert!(state
        .data_dir
        .join("generated/postfix/settings.cf")
        .exists());
}

#[tokio::test]
async fn wrong_setup_codes_lock_the_page() {
    let (app, state) = setup_app("setup-lock");
    let code = state.setup.lock().unwrap().code().unwrap().to_string();
    for _ in 0..setup::SETUP_ATTEMPTS {
        post_setup(&app, "WRONGCODE234").await;
    }
    let locked = post_setup(&app, &code).await;
    assert_eq!(locked.status(), StatusCode::FORBIDDEN);
    assert!(!state.admin_exists());
}

#[tokio::test]
async fn setup_rejects_bad_values_and_keeps_the_code() {
    let (app, state) = setup_app("setup-bad");
    let code = state.setup.lock().unwrap().code().unwrap().to_string();
    let form = send(&app, get("/setup", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let body =
        setup_body(&pre, &code).replace("password2=setup-password-1", "password2=other-password-9");
    let response = send(&app, post("/setup", &format!("{PRE_COOKIE}={pre}"), &body)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(text(response).await.contains("not the same"));
    assert!(!state.admin_exists());
    assert_eq!(post_setup(&app, &code).await.status(), StatusCode::OK);
}

#[test]
fn the_initial_password_file_creates_the_administrator() {
    let dir = data_dir("setup-file", false);
    let file = dir.join("initial-password");
    std::fs::write(&file, "file-password-1\n").unwrap();
    assert!(
        setup::create_admin_from_file(&dir, "copies.invalid", &file, "backup.example.test")
            .unwrap()
    );
    let settings = crate::state::Settings::read(&dir.join("settings.toml")).unwrap();
    assert!(crate::secrets::verify_admin_password(
        "file-password-1",
        &settings.admin_password_hash
    ));
    // An existing administrator is never replaced.
    std::fs::write(&file, "other-password-2").unwrap();
    assert!(
        !setup::create_admin_from_file(&dir, "copies.invalid", &file, "x.example.test").unwrap()
    );
    // With the administrator in place, no setup page is offered.
    let state = AppState::new(quick_config(), dir);
    assert!(state.setup.lock().unwrap().code().is_none());
}

// ---- the settings page (ticket E4-11, part B) ------------------------------

/// A set-up appliance with a signed-in administrator: the app, the state,
/// the fake control, the session cookie and the session token.
async fn configured(name: &str) -> (Router, Shared, FakeHandle, String, String) {
    let (app, state, control) = setup_app_with_control(name);
    let code = state.setup.lock().unwrap().code().unwrap().to_string();
    assert_eq!(post_setup(&app, &code).await.status(), StatusCode::OK);
    let form = send(&app, get("/login", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let login = send(
        &app,
        post(
            "/login",
            &format!("{PRE_COOKIE}={pre}"),
            &format!("csrf={pre}&password=setup-password-1"),
        ),
    )
    .await;
    let id = set_cookie(&login, SESSION_COOKIE).unwrap();
    let token = token_of(&state, &id);
    (app, state, control, format!("{SESSION_COOKIE}={id}"), token)
}

/// The version field of the settings form.
async fn state_version(app: &Router, cookies: &str) -> String {
    let body = text(send(app, get("/settings", cookies)).await).await;
    let at = body.find("name=\"state_version\" value=\"").unwrap() + 28;
    body[at..at + 16].to_string()
}

fn settings_body(token: &str, version: &str, lifetime: &str) -> String {
    format!(
        "csrf={token}&state_version={version}&public_hostname=backup.example.test&main=main\
         &queue_lifetime_days={lifetime}&recipient_policy=any&submission_rate_limit=1\
         &dkim_selector=backup"
    )
}

fn live_setting(state: &AppState, name: &str) -> String {
    let content =
        std::fs::read_to_string(state.data_dir.join("generated/postfix/settings.cf")).unwrap();
    content
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} = ")))
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn settings_change_is_applied_and_visible_in_the_live_files() {
    let (app, state, control, cookies, token) = configured("settings-change").await;
    let version = state_version(&app, &cookies).await;
    let response = send(
        &app,
        post(
            "/settings",
            &cookies,
            &settings_body(&token, &version, "50"),
        ),
    )
    .await;
    let status = response.status();
    let body = text(response).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Applied and verified"), "{body}");
    assert_eq!(live_setting(&state, "maximal_queue_lifetime"), "50d");
    // The fake mail server applied it at the reload (apply-settings).
    let live = control.lock().await.live.clone().unwrap();
    assert_eq!(live.postfix_settings["maximal_queue_lifetime"], "50d");

    // The same values again: nothing to do.
    let version = state_version(&app, &cookies).await;
    let same = text(
        send(
            &app,
            post(
                "/settings",
                &cookies,
                &settings_body(&token, &version, "50"),
            ),
        )
        .await,
    )
    .await;
    assert!(same.contains("Nothing changed."));
}

#[tokio::test]
async fn a_stale_form_and_read_only_fields_are_refused() {
    let (app, state, _, cookies, token) = configured("settings-refused").await;
    let stale = send(
        &app,
        post(
            "/settings",
            &cookies,
            &settings_body(&token, "0000000000000000", "50"),
        ),
    )
    .await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert!(text(stale)
        .await
        .contains("changed since you opened this page"));

    let version = state_version(&app, &cookies).await;
    let crafted = format!(
        "{}&l_name=other.invalid",
        settings_body(&token, &version, "50")
    );
    let response = send(&app, post("/settings", &cookies, &crafted)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let settings = crate::state::Settings::read(&state.data_dir.join("settings.toml")).unwrap();
    assert_eq!(settings.l_name, "copies.invalid");
    assert_eq!(settings.queue_lifetime_days, 100, "nothing was saved");
}

#[tokio::test]
async fn the_selector_is_fixed_once_a_domain_exists() {
    let (app, state, _, cookies, token) = configured("settings-selector").await;
    let settings = crate::state::Settings::read(&state.data_dir.join("settings.toml")).unwrap();
    let mut mail = crate::state::Mail::read(&state.data_dir.join("mail.toml")).unwrap();
    mail.domains.push(crate::state::Domain {
        domain: "client.test".to_string(),
        enabled: true,
        catch_all: false,
        mailboxes: Vec::new(),
    });
    mail.write_file(&state.data_dir.join("mail.toml"), &settings)
        .unwrap();
    let version = state_version(&app, &cookies).await;
    let body = settings_body(&token, &version, "100")
        .replace("dkim_selector=backup", "dkim_selector=other");
    let response = send(&app, post("/settings", &cookies, &body)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(text(response).await.contains("fixed once a domain exists"));
}

/// A failing apply (injected) is rolled back: the page shows the error and
/// the original values stay.
#[tokio::test]
async fn a_failing_settings_apply_rolls_back() {
    let (app, state, control, cookies, token) = configured("settings-fail").await;
    {
        let mut fake = control.lock().await;
        // The setup already reloaded: count the calls from here.
        fake.calls.clear();
        fake.set_failure_injection(crate::docker::fake::FailureInjection::FirstOfCommand(
            crate::docker::known_commands::KnownCommand::Reload,
        ));
    }
    let version = state_version(&app, &cookies).await;
    let response = send(
        &app,
        post(
            "/settings",
            &cookies,
            &settings_body(&token, &version, "60"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = text(response).await;
    assert!(body.contains("rolled back"), "{body}");
    assert!(
        body.contains("value=\"100\""),
        "the original value is shown"
    );
    assert_eq!(live_setting(&state, "maximal_queue_lifetime"), "100d");
}

#[tokio::test]
async fn changing_the_password_ends_the_other_sessions() {
    let (app, state, _, cookies, token) = configured("settings-password").await;
    let form = send(&app, get("/login", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let other = send(
        &app,
        post(
            "/login",
            &format!("{PRE_COOKIE}={pre}"),
            &format!("csrf={pre}&password=setup-password-1"),
        ),
    )
    .await;
    let other = format!(
        "{SESSION_COOKIE}={}",
        set_cookie(&other, SESSION_COOKIE).unwrap()
    );

    let wrong = send(
        &app,
        post(
            "/settings/password",
            &cookies,
            &format!("csrf={token}&current=wrong-password-1&password=new-password-12&password2=new-password-12"),
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let ok = send(
        &app,
        post(
            "/settings/password",
            &cookies,
            &format!("csrf={token}&current=setup-password-1&password=new-password-12&password2=new-password-12"),
        ),
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert!(
        location(&send(&app, get("/", &other)).await).starts_with("/login"),
        "the other session survived"
    );
    assert_eq!(
        send(&app, get("/", &cookies)).await.status(),
        StatusCode::OK,
        "this session ends too"
    );
    let settings = crate::state::Settings::read(&state.data_dir.join("settings.toml")).unwrap();
    assert!(crate::secrets::verify_admin_password(
        "new-password-12",
        &settings.admin_password_hash
    ));
}

/// While an apply runs, saving says so and does not queue the change.
#[tokio::test]
async fn a_save_while_an_apply_runs_is_refused_with_a_message() {
    let (app, state, _, cookies, token) = configured("settings-busy").await;
    let version = state_version(&app, &cookies).await;
    state
        .test_busy
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let response = send(
        &app,
        post(
            "/settings",
            &cookies,
            &settings_body(&token, &version, "70"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(text(response)
        .await
        .contains("Another change is being applied"));
    assert_eq!(live_setting(&state, "maximal_queue_lifetime"), "100d");
}

// ---- the domains pages (ticket E4-12) ---------------------------------------

/// Make the fake key generator answer with the fixture key pair.
async fn script_key_generator(control: &FakeHandle) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/apply/keys/testdata");
    let key = std::fs::read_to_string(dir.join("fixture-private.key")).unwrap();
    let record = std::fs::read_to_string(dir.join("fixture-record.txt")).unwrap();
    control.lock().await.push_script_match(
        crate::docker::fake::ScriptMatch::RunKeyGenerator,
        crate::docker::fake::ScriptedOutcome::Ok {
            exit_code: 0,
            stdout: format!("{}\n{}\n", key.trim_end(), record.trim_end()),
            stderr: String::new(),
        },
    );
}

/// Add a domain through the form and its confirmation; returns the result page.
async fn add_domain(app: &Router, cookies: &str, token: &str, name: &str) -> String {
    let confirm = send(
        app,
        post(
            "/domains/new",
            cookies,
            &format!("csrf={token}&name={name}"),
        ),
    )
    .await;
    assert_eq!(confirm.status(), StatusCode::OK);
    assert!(text(confirm)
        .await
        .contains("A signing key will be created"));
    let applied = send(app, post("/confirm", cookies, &format!("csrf={token}"))).await;
    assert_eq!(location(&applied), "/result");
    text(send(app, get("/result", cookies)).await).await
}

fn mail_of(state: &AppState) -> crate::state::Mail {
    crate::state::Mail::read(&state.data_dir.join("mail.toml")).unwrap()
}

#[tokio::test]
async fn add_a_domain_creates_its_key_and_shows_its_dns_record() {
    let (app, state, control, cookies, token) = configured("domain-add").await;
    script_key_generator(&control).await;
    let result = add_domain(&app, &cookies, &token, "third.test").await;
    assert!(result.contains("Applied and verified"), "{result}");
    assert!(mail_of(&state)
        .domains
        .iter()
        .any(|d| d.domain == "third.test"));
    assert!(crate::apply::keys::key_present(
        &state.keys_dir,
        "third.test"
    ));
    // The result survives a refresh (it is read from the journal).
    let again = text(send(&app, get("/result", &cookies)).await).await;
    assert!(again.contains("Applied and verified"));
    // The DNS section shows the renderer's text, byte for byte.
    let dns = std::fs::read_to_string(state.data_dir.join("dns-output/third.test.txt")).unwrap();
    let page = text(send(&app, get("/domains/view?name=third.test", &cookies)).await).await;
    let shown = page
        .replace("&#x2f;", "/")
        .replace("&#x27;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    assert!(
        shown.contains(dns.trim_end()),
        "the DNS record is not shown as rendered"
    );
    let list = text(send(&app, get("/domains", &cookies)).await).await;
    assert!(list.contains("third.test") && list.contains("Present"));
}

/// A failed add (the key generator fails) leaves no key folder, no domain,
/// and says nothing was changed.
#[tokio::test]
async fn a_failed_add_leaves_nothing() {
    let (app, state, _, cookies, token) = configured("domain-add-fail").await;
    let result = add_domain(&app, &cookies, &token, "third.test").await;
    assert!(
        result.contains("Nothing") && result.contains("rolled back"),
        "{result}"
    );
    assert!(!mail_of(&state)
        .domains
        .iter()
        .any(|d| d.domain == "third.test"));
    assert!(!state.keys_dir.join("third.test").exists());
}

/// Injection attempts in the domain name are refused by the validation and
/// no command runs (A9 part).
#[tokio::test]
async fn injection_attempts_in_a_domain_name_run_no_command() {
    let (app, _, control, cookies, token) = configured("domain-inject").await;
    control.lock().await.calls.clear();
    let long = "a".repeat(300);
    for name in [
        "a%3Btouch+x.test",
        "%24%28id%29.test",
        "a%0Ab.test",
        "..%2F..%2Fetc",
        long.as_str(),
        "%D1%81lient.test",
        "copies.invalid",
        "x.invalid",
    ] {
        let response = send(
            &app,
            post(
                "/domains/new",
                &cookies,
                &format!("csrf={token}&name={name}"),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{name}");
    }
    assert!(control.lock().await.calls.is_empty(), "a command ran");
}

#[tokio::test]
async fn deleting_a_domain_needs_its_name_and_removes_its_key() {
    let (app, state, control, cookies, token) = configured("domain-delete").await;
    script_key_generator(&control).await;
    add_domain(&app, &cookies, &token, "third.test").await;
    let page = text(send(&app, get("/domains/delete?name=third.test", &cookies)).await).await;
    assert!(page.contains("signing key") && page.contains("mail stored"));
    let wrong = send(
        &app,
        post(
            "/domains/delete",
            &cookies,
            &format!("csrf={token}&name=third.test&typed=third"),
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::CONFLICT);
    assert!(mail_of(&state)
        .domains
        .iter()
        .any(|d| d.domain == "third.test"));
    let gone = send(
        &app,
        post(
            "/domains/delete",
            &cookies,
            &format!("csrf={token}&name=third.test&typed=third.test"),
        ),
    )
    .await;
    assert_eq!(location(&gone), "/result");
    assert!(!mail_of(&state)
        .domains
        .iter()
        .any(|d| d.domain == "third.test"));
    assert!(!state.keys_dir.join("third.test").exists());
}

#[tokio::test]
async fn disable_enable_and_the_catch_all() {
    let (app, state, control, cookies, token) = configured("domain-modify").await;
    script_key_generator(&control).await;
    add_domain(&app, &cookies, &token, "third.test").await;
    let confirm_and_apply = |body: String| {
        let app = app.clone();
        let cookies = cookies.clone();
        let token = token.clone();
        async move {
            let confirm = send(&app, post_path(&body, &cookies)).await;
            assert_eq!(confirm.status(), StatusCode::OK);
            send(&app, post("/confirm", &cookies, &format!("csrf={token}"))).await;
            text(send(&app, get("/result", &cookies)).await).await
        }
    };
    let off = confirm_and_apply(format!(
        "/domains/enable|csrf={token}&name=third.test&enabled=no"
    ))
    .await;
    assert!(off.contains("Applied and verified"), "{off}");
    assert!(
        !mail_of(&state)
            .domains
            .iter()
            .find(|d| d.domain == "third.test")
            .unwrap()
            .enabled
    );
    let on = confirm_and_apply(format!(
        "/domains/catch-all|csrf={token}&name=third.test&on=yes&password=catch-password-1&password2=catch-password-1"
    ))
    .await;
    assert!(on.contains("Applied and verified"), "{on}");
    assert!(
        mail_of(&state)
            .domains
            .iter()
            .find(|d| d.domain == "third.test")
            .unwrap()
            .catch_all
    );
}

/// `path|body` as a POST request.
fn post_path(spec: &str, cookies: &str) -> HttpRequest<Body> {
    let (path, body) = spec.split_once('|').unwrap();
    post(path, cookies, body)
}

/// A missing key is shown prominently, and the only way to create one is
/// the confirmed action that needs the typed name.
#[tokio::test]
async fn a_missing_key_is_shown_and_a_new_one_needs_the_typed_name() {
    let (app, state, control, cookies, token) = configured("domain-key").await;
    script_key_generator(&control).await;
    add_domain(&app, &cookies, &token, "third.test").await;
    std::fs::remove_dir_all(state.keys_dir.join("third.test")).unwrap();
    let page = text(send(&app, get("/domains/view?name=third.test", &cookies)).await).await;
    assert!(page.contains("The signing key for this") && page.contains("must be"));
    let wrong = send(
        &app,
        post(
            "/domains/new-key",
            &cookies,
            &format!("csrf={token}&name=third.test&typed=wrong"),
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::CONFLICT);
    assert!(!crate::apply::keys::key_present(
        &state.keys_dir,
        "third.test"
    ));
    send(
        &app,
        post(
            "/domains/new-key",
            &cookies,
            &format!("csrf={token}&name=third.test&typed=third.test"),
        ),
    )
    .await;
    assert!(crate::apply::keys::key_present(
        &state.keys_dir,
        "third.test"
    ));
}

// ---- the mailboxes pages (ticket E4-13) -------------------------------------

/// A configured appliance with the domain third.test.
async fn with_domain(name: &str) -> (Router, Shared, FakeHandle, String, String) {
    let (app, state, control, cookies, token) = configured(name).await;
    script_key_generator(&control).await;
    let result = add_domain(&app, &cookies, &token, "third.test").await;
    assert!(result.contains("Applied and verified"), "{result}");
    (app, state, control, cookies, token)
}

fn local_parts(state: &AppState) -> Vec<String> {
    let mut names: Vec<String> = mail_of(state)
        .domains
        .iter()
        .find(|d| d.domain == "third.test")
        .unwrap()
        .mailboxes
        .iter()
        .map(|m| m.local_part.clone())
        .collect();
    names.sort();
    names
}

/// Confirm the pending change and return the result page.
async fn confirm_and_result(app: &Router, cookies: &str, token: &str) -> String {
    send(app, post("/confirm", cookies, &format!("csrf={token}"))).await;
    text(send(app, get("/result", cookies)).await).await
}

#[tokio::test]
async fn a_generated_password_is_shown_once_after_success() {
    let (app, state, _, cookies, token) = with_domain("mbx-generate").await;
    let confirm = send(
        &app,
        post(
            "/mailboxes/add",
            &cookies,
            &format!("csrf={token}&domain=third.test&local_part=anna&generate=on"),
        ),
    )
    .await;
    let confirm_page = text(confirm).await;
    assert!(confirm_page.contains("anna@third.test will be created"));
    let result = confirm_and_result(&app, &cookies, &token).await;
    assert!(result.contains("Applied and verified"), "{result}");
    assert!(
        result.contains("verified 1 of 1 changed passwords by login"),
        "{result}"
    );
    assert!(result.contains("Copy it now"));
    let again = text(send(&app, get("/result", &cookies)).await).await;
    assert!(
        !again.contains("Copy it now"),
        "the password was shown a second time"
    );
    assert!(local_parts(&state).contains(&"anna".to_string()));
    let journal = std::fs::read_to_string(state.data_dir.join("journal")).unwrap();
    let shown = result
        .split("value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    crate::secrets::assert_no_sentinel(&[&journal], shown);
}

#[tokio::test]
async fn change_a_password_and_delete_a_mailbox() {
    let (app, state, _, cookies, token) = with_domain("mbx-change").await;
    send(
        &app,
        post(
            "/mailboxes/add",
            &cookies,
            &format!("csrf={token}&domain=third.test&local_part=anna&password=anna-password-1&password2=anna-password-1"),
        ),
    )
    .await;
    confirm_and_result(&app, &cookies, &token).await;
    send(
        &app,
        post(
            "/mailboxes/password",
            &cookies,
            &format!("csrf={token}&domain=third.test&local_part=anna&password=anna-password-2&password2=anna-password-2"),
        ),
    )
    .await;
    let result = confirm_and_result(&app, &cookies, &token).await;
    assert!(result.contains("Applied and verified"), "{result}");
    // Without the confirmation box, nothing is deleted.
    let refused = send(
        &app,
        post(
            "/mailboxes/delete",
            &cookies,
            &format!("csrf={token}&domain=third.test&local_part=anna"),
        ),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert!(local_parts(&state).contains(&"anna".to_string()));
    send(
        &app,
        post(
            "/mailboxes/delete",
            &cookies,
            &format!("csrf={token}&domain=third.test&local_part=anna&confirm=on"),
        ),
    )
    .await;
    assert!(!local_parts(&state).contains(&"anna".to_string()));
}

fn bulk_post(token: &str, text: &str) -> String {
    let encoded: String = text
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("csrf={token}&domain=third.test&text={encoded}")
}

fn preview_token(page: &str) -> String {
    let at = page.find("name=\"token\" value=\"").unwrap() + 20;
    page[at..at + 64].to_string()
}

/// A8: bad input is reported with line numbers before anything changes;
/// the preview shows exactly the difference and no password; the store
/// keeps the passwords only until the confirmation.
#[tokio::test]
async fn bulk_preview_and_confirm() {
    let (app, state, _, cookies, token) = with_domain("mbx-bulk").await;
    seed_mailboxes(&app, &cookies, &token).await;
    let bad = send(
        &app,
        post(
            "/mailboxes/bulk",
            &cookies,
            &bulk_post(
                &token,
                "anna,anna-password-1\nzoe@other.test,zoe-password-12\nbob\n",
            ),
        ),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    let bad_page = text(bad).await;
    assert!(
        bad_page.contains("Line 2:") && bad_page.contains("Line 3:"),
        "{bad_page}"
    );
    assert!(state.previews.lock().unwrap().is_empty());

    // dora and ed exist (from the domain fixture): keep dora, delete ed,
    // create anna with a password containing a comma and quotes.
    let list = "dora\nanna,\"secret, \"\"pass\"\" 1\"\n";
    let preview = send(
        &app,
        post("/mailboxes/bulk", &cookies, &bulk_post(&token, list)),
    )
    .await;
    let page = text(preview).await;
    assert!(
        page.contains("ed@third.test"),
        "the deletion is listed: {page}"
    );
    assert!(page.contains("will be destroyed"));
    assert!(
        !page.contains("secret") && !page.contains("pass&quot;"),
        "a password is in the preview"
    );
    let ptoken = preview_token(&page);
    assert_eq!(state.previews.lock().unwrap().len(), 1);

    // A deletion needs the typed count.
    let untyped = send(
        &app,
        post(
            "/mailboxes/bulk/confirm",
            &cookies,
            &format!("csrf={token}&token={ptoken}&deletions=2"),
        ),
    )
    .await;
    assert_eq!(untyped.status(), StatusCode::CONFLICT);
    assert!(
        state.previews.lock().unwrap().is_empty(),
        "a used preview is erased"
    );

    let preview = send(
        &app,
        post("/mailboxes/bulk", &cookies, &bulk_post(&token, list)),
    )
    .await;
    let ptoken = preview_token(&text(preview).await);
    send(
        &app,
        post(
            "/mailboxes/bulk/confirm",
            &cookies,
            &format!("csrf={token}&token={ptoken}&deletions=1"),
        ),
    )
    .await;
    let result = text(send(&app, get("/result", &cookies)).await).await;
    assert!(result.contains("Applied and verified"), "{result}");
    assert_eq!(local_parts(&state), vec!["anna", "dora"]);
    assert!(state.previews.lock().unwrap().is_empty());
    // The quoted password works (the fake checks logins against the hash).
    let hash = mail_of(&state)
        .domains
        .iter()
        .find(|d| d.domain == "third.test")
        .unwrap()
        .mailboxes
        .iter()
        .find(|m| m.local_part == "anna")
        .unwrap()
        .password_hash
        .clone();
    assert!(crate::secrets::verify_mailbox_password(
        "secret, \"pass\" 1",
        &hash
    ));
}

/// A preview of another session, or one made before another change, is
/// refused; nothing is applied.
#[tokio::test]
async fn a_foreign_or_stale_preview_is_refused() {
    let (app, state, _, cookies, token) = with_domain("mbx-stale").await;
    seed_mailboxes(&app, &cookies, &token).await;
    let preview = send(
        &app,
        post(
            "/mailboxes/bulk",
            &cookies,
            &bulk_post(&token, "dora\ned\nanna,anna-password-1\n"),
        ),
    )
    .await;
    let ptoken = preview_token(&text(preview).await);
    // Another change lands first (a mailbox added directly).
    send(
        &app,
        post(
            "/mailboxes/add",
            &cookies,
            &format!("csrf={token}&domain=third.test&local_part=bert&password=bert-password-1&password2=bert-password-1"),
        ),
    )
    .await;
    confirm_and_result(&app, &cookies, &token).await;
    let stale = send(
        &app,
        post(
            "/mailboxes/bulk/confirm",
            &cookies,
            &format!("csrf={token}&token={ptoken}"),
        ),
    )
    .await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert!(text(stale).await.contains("changed since the preview"));
    assert!(!local_parts(&state).contains(&"anna".to_string()));

    // A token of another session.
    let preview = send(
        &app,
        post(
            "/mailboxes/bulk",
            &cookies,
            &bulk_post(&token, "dora\ned\nbert\nanna,anna-password-1\n"),
        ),
    )
    .await;
    let ptoken = preview_token(&text(preview).await);
    let other = log_in_with(&app, "setup-password-1").await;
    let other_token = token_of(&state, &other);
    let foreign = send(
        &app,
        post(
            "/mailboxes/bulk/confirm",
            &format!("{SESSION_COOKIE}={other}"),
            &format!("csrf={other_token}&token={ptoken}"),
        ),
    )
    .await;
    assert_eq!(foreign.status(), StatusCode::CONFLICT);
    assert!(!local_parts(&state).contains(&"anna".to_string()));
}

/// Log in with a password; returns the session identifier.
async fn log_in_with(app: &Router, password: &str) -> String {
    let form = send(app, get("/login", "")).await;
    let pre = set_cookie(&form, PRE_COOKIE).unwrap();
    let response = send(
        app,
        post(
            "/login",
            &format!("{PRE_COOKIE}={pre}"),
            &format!("csrf={pre}&password={password}"),
        ),
    )
    .await;
    set_cookie(&response, SESSION_COOKIE).unwrap()
}

/// Create dora and ed in third.test through the bulk edit.
async fn seed_mailboxes(app: &Router, cookies: &str, token: &str) {
    let list = "dora,dora-password-1\ned,ed-password-12\n";
    let preview = send(
        app,
        post("/mailboxes/bulk", cookies, &bulk_post(token, list)),
    )
    .await;
    let ptoken = preview_token(&text(preview).await);
    send(
        app,
        post(
            "/mailboxes/bulk/confirm",
            cookies,
            &format!("csrf={token}&token={ptoken}"),
        ),
    )
    .await;
    let result = text(send(app, get("/result", cookies)).await).await;
    assert!(
        result.contains("verified 2 of 2 changed passwords"),
        "{result}"
    );
}

// ---- the status page (ticket E4-14) -----------------------------------------

#[tokio::test]
async fn status_shows_the_components_the_queue_and_the_facts() {
    let (app, _, _, cookies, _) = configured("status-page").await;
    let page = text(send(&app, get("/status", &cookies)).await).await;
    for expected in [
        "mta",
        "imap",
        "dkim",
        "webmail",
        "No message is waiting",
        "Queue lifetime",
        "100 days",
    ] {
        assert!(page.contains(expected), "missing {expected}");
    }
    assert!(page.contains("Re-apply from the saved state"));
    assert!(!page.contains("/restart"), "no restart buttons in v1");
}

#[tokio::test]
async fn reapply_flush_and_check_run_and_are_journaled() {
    let (app, state, _, cookies, token) = configured("status-actions").await;
    let reapplied = text(
        send(
            &app,
            post("/status/reapply", &cookies, &format!("csrf={token}")),
        )
        .await,
    )
    .await;
    assert!(
        reapplied.contains("Re-applied from the saved state"),
        "{reapplied}"
    );
    let flushed = text(
        send(
            &app,
            post("/status/flush", &cookies, &format!("csrf={token}")),
        )
        .await,
    )
    .await;
    assert!(flushed.contains("The queue was flushed"), "{flushed}");
    let checked = text(
        send(
            &app,
            post("/status/check", &cookies, &format!("csrf={token}")),
        )
        .await,
    )
    .await;
    assert!(checked.contains("No drift found."), "{checked}");
    let journal = std::fs::read_to_string(state.data_dir.join("journal")).unwrap();
    assert!(journal.contains("queue flush"));
}

/// A condition appears while it lasts and disappears when it is resolved.
#[tokio::test]
async fn pending_deletions_and_drift_appear_and_disappear() {
    let (app, state, _, cookies, token) = configured("status-conditions").await;
    let pending = crate::apply::delete::pending_file_path(&state.data_dir);
    std::fs::write(&pending, "third.test:zoe\n").unwrap();
    let page = text(send(&app, get("/status", &cookies)).await).await;
    assert!(page.contains("mailbox deletions are not finished"));
    std::fs::remove_file(&pending).unwrap();
    let page = text(send(&app, get("/status", &cookies)).await).await;
    assert!(!page.contains("mailbox deletions are not finished"));

    std::fs::write(
        state.data_dir.join("generated/postfix/transport"),
        "hand edit\n",
    )
    .unwrap();
    let checked = text(
        send(
            &app,
            post("/status/check", &cookies, &format!("csrf={token}")),
        )
        .await,
    )
    .await;
    assert!(
        checked.contains("differs from the saved state") || checked.contains("Drift found"),
        "{checked}"
    );
    let banner = text(send(&app, get("/status/banner", &cookies)).await).await;
    assert!(banner.contains("need attention"));
    send(
        &app,
        post("/status/reapply", &cookies, &format!("csrf={token}")),
    )
    .await;
    let checked = text(
        send(
            &app,
            post("/status/check", &cookies, &format!("csrf={token}")),
        )
        .await,
    )
    .await;
    assert!(checked.contains("No drift found."), "{checked}");
}

/// The page loads when the container system cannot be reached.
#[tokio::test]
async fn status_without_the_container_system() {
    let (app, _) = app("status-unreachable", true);
    let id = log_in(&app).await;
    let response = send(&app, get("/status", &format!("{SESSION_COOKIE}={id}"))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(text(response).await.contains("cannot be reached"));
}
