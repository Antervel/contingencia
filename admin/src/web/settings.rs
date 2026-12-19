// The settings page (ticket E4-11, part B): the current settings, the
// editable ones in a form, the read-only ones with the reason; saving runs
// the apply and shows the plan summary and the result. The administrator's
// password is changed in a separate form.
//
// Decision (step 8): no "test connection" to `main` in v1. It needs a new
// known command in `mta` that opens connections on request; the page states
// plainly that a wrong address cannot be detected by the checks.

use super::pages::{Message, SettingsPage, VERSION};
use super::runner::{Done, Work};
use super::{page, AppState, SessionInfo, Shared};
use crate::apply::plan::StateSet;
use crate::secrets::{self, Secret};
use crate::state::{Mail, Settings};
use axum::extract::{Form, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Extension;

/// The state on disk, with its version (the state identifier).
fn current(state: &AppState) -> Result<(StateSet, String), String> {
    let settings =
        Settings::read(&state.data_dir.join("settings.toml")).map_err(|e| e.to_string())?;
    let mail = Mail::read(&state.data_dir.join("mail.toml")).map_err(|e| e.to_string())?;
    let set = StateSet { settings, mail };
    let version = crate::apply::exec::pipeline::state_id(&set);
    Ok((set, version))
}

/// The settings page, with messages.
fn render(
    state: &AppState,
    session: &SessionInfo,
    messages: Vec<Message>,
    status: StatusCode,
) -> Response {
    match current(state) {
        Ok((set, version)) => page(
            status,
            SettingsPage {
                signed_in: true,
                csrf: session.csrf.clone(),
                messages,
                version: VERSION,
                state_version: version,
                selector_fixed: !set.mail.domains.is_empty(),
                busy: state.pipeline_busy(),
                settings: set.settings,
            },
        ),
        Err(e) => axum::response::IntoResponse::into_response(super::AppError(anyhow::anyhow!(
            "read the state: {e}"
        ))),
    }
}

pub async fn show(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    render(&state, &session, Vec::new(), StatusCode::OK)
}

#[derive(serde::Deserialize)]
pub struct SettingsPost {
    state_version: String,
    public_hostname: String,
    main: String,
    queue_lifetime_days: String,
    #[serde(default)]
    recipient_policy: String,
    submission_rate_limit: String,
    dkim_selector: Option<String>,
    /// Never accepted: L is read-only (posted only by a crafted request).
    l_name: Option<String>,
}

/// Save the settings: refuse a stale form, a busy pipeline and read-only
/// fields; do nothing when nothing changed; otherwise apply.
pub async fn save(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<SettingsPost>,
) -> Response {
    let fail = |text: String, status: StatusCode| {
        render(&state, &session, vec![Message::error(text)], status)
    };
    let Ok((old, version)) = current(&state) else {
        return fail(
            "The settings cannot be read.".to_string(),
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    if post.state_version != version {
        return fail(
            "The settings changed since you opened this page; please reload.".to_string(),
            StatusCode::CONFLICT,
        );
    }
    if post
        .l_name
        .as_deref()
        .is_some_and(|l| l != old.settings.l_name)
    {
        return fail(
            "The internal domain is set at install time and cannot be changed here.".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    let selector = post
        .dkim_selector
        .as_deref()
        .map(str::trim)
        .map(str::to_lowercase);
    if !old.mail.domains.is_empty()
        && selector
            .as_deref()
            .is_some_and(|s| s != old.settings.dkim_selector)
    {
        return fail(
            "The DKIM selector is fixed once a domain exists: changing it would invalidate every published DNS record.".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    let number = |text: &str| text.trim().parse::<u32>().ok();
    let (Some(lifetime), Some(rate)) = (
        number(&post.queue_lifetime_days),
        number(&post.submission_rate_limit),
    ) else {
        return fail(
            "The queue lifetime and the rate limit must be whole numbers.".to_string(),
            StatusCode::BAD_REQUEST,
        );
    };
    let settings = match old.settings.with_changes(
        Some(post.public_hostname.trim().to_lowercase()),
        Some(post.main.trim().to_lowercase()),
        None,
        Some(lifetime),
        Some(post.recipient_policy != "listed"),
        selector,
        Some(rate),
        None,
    ) {
        Ok(settings) => settings,
        Err(e) => return fail(e.to_string(), StatusCode::BAD_REQUEST),
    };
    if settings == old.settings {
        return render(
            &state,
            &session,
            vec![Message::ok("Nothing changed.")],
            StatusCode::OK,
        );
    }
    if state.pipeline_busy() {
        return fail(
            "Another change is being applied. Wait until it ends, then save again.".to_string(),
            StatusCode::SERVICE_UNAVAILABLE,
        );
    }
    let new = StateSet {
        settings,
        mail: old.mail.clone(),
    };
    let summary = crate::apply::plan::compute_change_set(&old, &new)
        .map(|c| crate::apply::plan::summarize(&crate::apply::plan::build_plan(&c), &c).human)
        .unwrap_or_default();
    let work = Work::Apply {
        old: Box::new(old),
        new: Box::new(new),
        logins: Vec::new(),
    };
    match (state.runner)(work).await {
        Ok(Done::Applied(result)) if result.is_applied_and_verified() => render(
            &state,
            &session,
            vec![Message::ok(format!("{summary} {result}."))],
            StatusCode::OK,
        ),
        Ok(Done::Applied(result)) => fail(
            format!("{summary} {result}."),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        Ok(Done::Reconciled(_)) => fail(
            "Unexpected result.".to_string(),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        Err(e) => fail(e, StatusCode::SERVICE_UNAVAILABLE),
    }
}

#[derive(serde::Deserialize)]
pub struct PasswordPost {
    current: String,
    password: String,
    password2: String,
}

/// Change the administrator's password: the current one is required; on
/// success every other session ends. Only settings.toml changes (the same
/// safe write as a commit, under the apply lock).
pub async fn change_password(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<PasswordPost>,
) -> Response {
    let fail = |text: &str, status: StatusCode| {
        render(&state, &session, vec![Message::error(text)], status)
    };
    let current_password = Secret::new(post.current);
    let new_password = Secret::new(post.password);
    let hash = secrets::admin_hash_or_dummy(state.admin_hash());
    if !secrets::verify_admin_password(current_password.as_password(), &hash) {
        return fail("The current password is wrong.", StatusCode::UNAUTHORIZED);
    }
    if new_password.as_password() != post.password2 {
        return fail(
            "The two new passwords are not the same.",
            StatusCode::BAD_REQUEST,
        );
    }
    if let Err(e) = secrets::validate_password(new_password.as_password()) {
        return fail(&e, StatusCode::BAD_REQUEST);
    }
    let Some(_lock) = crate::apply::exec::lock::acquire(std::time::Duration::from_secs(5)).await
    else {
        return fail(
            "Another change is being applied. Try again when it ends.",
            StatusCode::SERVICE_UNAVAILABLE,
        );
    };
    let path = state.data_dir.join("settings.toml");
    let written = Settings::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|mut settings| {
            settings.admin_password_hash = secrets::hash_admin_password(new_password.as_password())
                .map_err(|e| e.to_string())?;
            settings.write_file(&path).map_err(|e| e.to_string())
        });
    if let Err(e) = written {
        return axum::response::IntoResponse::into_response(super::AppError(anyhow::anyhow!(
            "change the password: {e}"
        )));
    }
    state.sessions.destroy_all_except(&session.id);
    render(
        &state,
        &session,
        vec![Message::ok(
            "The password was changed. Every other session was ended.",
        )],
        StatusCode::OK,
    )
}
