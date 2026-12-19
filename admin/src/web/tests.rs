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
        let response = send(&app, get(spec.path, &cookies)).await;
        assert_eq!(response.status(), StatusCode::OK, "GET {}", spec.path);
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
    let (fresh, _) = app("first-run", false);
    assert_eq!(location(&send(&fresh, get("/", "")).await), "/setup");
    assert_eq!(location(&send(&fresh, get("/login", "")).await), "/setup");
    assert_eq!(
        send(&fresh, get("/setup", "")).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        send(&fresh, get("/healthz", "")).await.status(),
        StatusCode::OK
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
