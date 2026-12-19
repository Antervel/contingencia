// First-run setup (ticket E4-11, part A).
//
// Before an administrator exists, the setup page needs a one-time setup
// code, printed once to the container's log at start and kept only in
// memory: the proof that the visitor has access to the host. After a few
// wrong codes the page is locked until the service restarts. The code is
// gone once used. Alternatively the installer gives the initial password in
// a secret file (CONTINGENCY_ADMIN_PASSWORD_FILE): the administrator is then
// created at start and the setup page is never offered.

use super::pages::{Message, SetupDonePage, SetupForm, SetupPage, VERSION};
use super::runner::{Done, Work};
use super::{cookie, forbidden, tokens_equal, AppState, Shared, PRE_COOKIE};
use crate::secrets::{self, Secret};
use crate::state::{Mail, Settings};
use axum::extract::{Form, FromRequest, Request, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use std::path::Path;
use tracing::{info, warn};

/// Wrong setup codes before the page is locked until a restart.
pub const SETUP_ATTEMPTS: u32 = 5;

/// The characters of a setup code: no look-alikes (0/O, 1/l/I).
const CODE_CHARS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// The one-time setup code.
#[derive(Debug)]
pub struct SetupGuard {
    code: Option<String>,
    failures: u32,
}

impl SetupGuard {
    /// A new code, unless an administrator exists.
    pub fn new(admin_exists: bool) -> Self {
        let code = (!admin_exists).then(|| {
            use rand::Rng;
            let mut rng = rand::rngs::OsRng;
            (0..12)
                .map(|_| CODE_CHARS[rng.gen_range(0..CODE_CHARS.len())] as char)
                .collect()
        });
        Self { code, failures: 0 }
    }

    /// The code to print once to the log at start.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    fn locked(&self) -> bool {
        self.failures >= SETUP_ATTEMPTS
    }

    /// Check a code; a wrong one counts towards the lock.
    fn check(&mut self, given: &str) -> bool {
        if self.locked() {
            return false;
        }
        let right = self
            .code
            .as_deref()
            .is_some_and(|code| tokens_equal(code, given.trim()));
        if !right {
            self.failures += 1;
        }
        right
    }

    /// The code is used up.
    fn spend(&mut self) {
        self.code = None;
    }
}

/// The settings defaults of a new appliance (the setup form shows them).
pub fn default_form() -> SetupForm {
    SetupForm {
        code: String::new(),
        public_hostname: String::new(),
        main: "main".to_string(),
        dkim_selector: "backup".to_string(),
        queue_lifetime_days: "100".to_string(),
        accept_any_recipient: true,
        submission_rate_limit: "1".to_string(),
    }
}

/// The setup page.
pub async fn page(State(state): State<Shared>) -> Response {
    form_page(&state, default_form(), Vec::new(), StatusCode::OK)
}

fn form_page(
    state: &AppState,
    values: SetupForm,
    messages: Vec<Message>,
    status: StatusCode,
) -> Response {
    let token = super::session::random_token();
    let locked = state
        .setup
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .locked();
    let mut response = super::page(
        status,
        SetupPage {
            signed_in: false,
            csrf: token.clone(),
            messages,
            version: VERSION,
            internal_domain: state.internal_domain.clone(),
            values,
            locked,
            min_password: secrets::MIN_PASSWORD_LENGTH,
        },
    );
    response.headers_mut().append(
        header::SET_COOKIE,
        state.cookie(PRE_COOKIE, &token, "/", None),
    );
    response
}

#[derive(serde::Deserialize)]
pub struct SetupPost {
    csrf: String,
    code: String,
    password: String,
    password2: String,
    public_hostname: String,
    main: String,
    dkim_selector: String,
    queue_lifetime_days: String,
    #[serde(default)]
    recipient_policy: String,
    submission_rate_limit: String,
}

/// The setup form posted: check the code, validate, create the
/// administrator and the settings, write the state files (the first
/// commit), and run the first apply.
pub async fn submit(State(state): State<Shared>, request: Request) -> Response {
    let pre = cookie(&request, PRE_COOKIE);
    let Ok(Form(post)) = Form::<SetupPost>::from_request(request, &state).await else {
        return forbidden();
    };
    if pre.as_deref().map(|p| tokens_equal(p, &post.csrf)) != Some(true) {
        warn!("setup refused: missing or wrong form token");
        return forbidden();
    }
    let values = SetupForm {
        code: String::new(),
        public_hostname: post.public_hostname.trim().to_string(),
        main: post.main.trim().to_string(),
        dkim_selector: post.dkim_selector.trim().to_string(),
        queue_lifetime_days: post.queue_lifetime_days.trim().to_string(),
        accept_any_recipient: post.recipient_policy != "listed",
        submission_rate_limit: post.submission_rate_limit.trim().to_string(),
    };
    {
        let mut guard = state.setup.lock().unwrap_or_else(|e| e.into_inner());
        if guard.locked() {
            drop(guard);
            return form_page(&state, values, Vec::new(), StatusCode::FORBIDDEN);
        }
        if !guard.check(&post.code) {
            warn!("setup refused: wrong setup code");
            let locked = guard.locked();
            drop(guard);
            let text = if locked {
                "The setup code was wrong too many times. The page is locked until the service restarts."
            } else {
                "The setup code is wrong. It is printed once in the service log at start."
            };
            return form_page(
                &state,
                values,
                vec![Message::error(text)],
                StatusCode::UNAUTHORIZED,
            );
        }
    }
    let password = Secret::new(post.password);
    let mut problems = Vec::new();
    if password.as_password() != post.password2 {
        problems.push("The two passwords are not the same.".to_string());
    }
    if let Err(e) = secrets::validate_password(password.as_password()) {
        problems.push(e);
    }
    let settings = match build_settings(&values, &state.internal_domain, &password) {
        Ok(settings) => Some(settings),
        Err(e) => {
            problems.push(e);
            None
        }
    };
    let Some(settings) = settings.filter(|_| problems.is_empty()) else {
        // The code was right: it stays valid for the corrected form.
        state
            .setup
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .failures = 0;
        let messages = problems.into_iter().map(Message::error).collect();
        return form_page(&state, values, messages, StatusCode::BAD_REQUEST);
    };
    if let Err(e) = write_state(&state.data_dir, &settings) {
        return axum::response::IntoResponse::into_response(super::AppError::from(e));
    }
    state
        .setup
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .spend();
    info!("setup: the administrator and the settings were created");
    let (ok, detail) = match (state.runner)(Work::Reconcile).await {
        Ok(Done::Reconciled(report)) if report.consistent() => (true, report.summary()),
        Ok(Done::Reconciled(report)) => (false, report.summary()),
        Ok(Done::Applied(result)) => (result.is_applied_and_verified(), result.to_string()),
        Ok(_) => (false, "unexpected result".to_string()),
        Err(e) => (false, e),
    };
    super::page(
        if ok {
            StatusCode::OK
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        },
        SetupDonePage {
            signed_in: false,
            csrf: String::new(),
            messages: Vec::new(),
            version: VERSION,
            ok,
            detail,
        },
    )
}

/// The settings of a new appliance from the form values.
fn build_settings(values: &SetupForm, l_name: &str, password: &Secret) -> Result<Settings, String> {
    let number = |text: &str, what: &str| -> Result<u32, String> {
        text.parse()
            .map_err(|_| format!("The {what} must be a whole number."))
    };
    let settings = Settings {
        schema_version: 1,
        public_hostname: values.public_hostname.to_lowercase(),
        main: values.main.to_lowercase(),
        l_name: l_name.to_string(),
        queue_lifetime_days: number(&values.queue_lifetime_days, "queue lifetime")?,
        accept_any_recipient: values.accept_any_recipient,
        dkim_selector: values.dkim_selector.to_lowercase(),
        submission_rate_limit: number(&values.submission_rate_limit, "rate limit")?,
        admin_password_hash: secrets::hash_admin_password(password.as_password())
            .map_err(|e| format!("The password could not be stored: {e}"))?,
    };
    settings.validate().map_err(|e| e.to_string())?;
    Ok(settings)
}

/// Write the first state files: the settings and an empty mail state.
fn write_state(data_dir: &Path, settings: &Settings) -> Result<(), crate::state::StateError> {
    Mail::default().write_file(&data_dir.join("mail.toml"), settings)?;
    settings.write_file(&data_dir.join("settings.toml"))
}

/// The initial administrator from a secret file (ticket E4-11, step 1;
/// PRD IR-2), when no administrator exists yet: the settings get the
/// defaults, the administrator changes them on the settings page. Returns
/// whether an administrator was created.
pub fn create_admin_from_file(
    data_dir: &Path,
    l_name: &str,
    file: &Path,
    public_hostname: &str,
) -> Result<bool, String> {
    if data_dir.join("settings.toml").exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read the initial password file: {e}"))?;
    let password = Secret::new(text.trim_end_matches(['\n', '\r']).to_string());
    secrets::validate_password(password.as_password())
        .map_err(|e| format!("the initial password is not acceptable: {e}"))?;
    let mut values = default_form();
    values.public_hostname = public_hostname.to_string();
    let settings = build_settings(&values, l_name, &password)?;
    write_state(data_dir, &settings).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_code_is_offered_only_without_an_administrator() {
        assert!(SetupGuard::new(true).code().is_none());
        let guard = SetupGuard::new(false);
        let code = guard.code().unwrap();
        assert_eq!(code.len(), 12);
        assert!(code.bytes().all(|b| CODE_CHARS.contains(&b)));
    }

    #[test]
    fn wrong_codes_lock_the_page_and_a_spent_code_stops_working() {
        let mut guard = SetupGuard::new(false);
        let code = guard.code().unwrap().to_string();
        for _ in 0..SETUP_ATTEMPTS {
            assert!(!guard.check("WRONGWRONG22"));
        }
        assert!(guard.locked());
        assert!(!guard.check(&code), "locked: even the right code fails");

        let mut guard = SetupGuard::new(false);
        let code = guard.code().unwrap().to_string();
        assert!(guard.check(&code));
        guard.spend();
        assert!(!guard.check(&code));
    }
}
