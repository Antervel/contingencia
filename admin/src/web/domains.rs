// The domains pages (ticket E4-12): the list, a domain's details with its
// DNS records, add (with a confirmation of the plan), enable and disable,
// the catch-all, delete (typing the name), and a new key for a domain whose
// key is missing (typing the name). Every change goes through the apply
// pipeline; the result page reads the journal, so it survives a refresh.

use super::pages::{
    ConfirmPage, DomainDeletePage, DomainPage, DomainRow, DomainsPage, Message, NewDomainPage,
    ResultPage, VERSION,
};
use super::runner::Work;
use super::{page, AppState, SessionInfo, Shared};
use crate::apply::plan::StateSet;
use crate::apply::verify::Login;
use crate::secrets::{self, Secret};
use crate::state::{Domain, Mail, Mailbox, Settings};
use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Extension;

/// A change waiting for its confirmation.
pub struct Pending {
    old: StateSet,
    new: StateSet,
    logins: Vec<Login>,
    /// What the change does, in plain language.
    what: String,
    /// The state version the change was built from.
    version: String,
    /// A password the service generated, shown once after success.
    reveal: Option<(String, Secret)>,
}

pub(super) fn current(state: &AppState) -> Result<(StateSet, String), String> {
    let settings =
        Settings::read(&state.data_dir.join("settings.toml")).map_err(|e| e.to_string())?;
    let mail = Mail::read(&state.data_dir.join("mail.toml")).map_err(|e| e.to_string())?;
    let set = StateSet { settings, mail };
    let version = crate::apply::exec::pipeline::state_id(&set);
    Ok((set, version))
}

fn error(e: impl std::fmt::Display) -> Response {
    super::AppError(anyhow::anyhow!("{e}")).into_response()
}

/// The domains list.
pub async fn list(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    let (set, _) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let rows = set
        .mail
        .domains
        .iter()
        .map(|d| DomainRow {
            name: d.domain.clone(),
            enabled: d.enabled,
            mailboxes: d
                .mailboxes
                .iter()
                .filter(|m| m.local_part != "_catchall")
                .count(),
            catch_all: d.catch_all,
            key_present: crate::apply::keys::key_present(&state.keys_dir, &d.domain),
        })
        .collect();
    page(
        StatusCode::OK,
        DomainsPage {
            signed_in: true,
            csrf: session.csrf,
            messages: Vec::new(),
            version: VERSION,
            rows,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct NameQuery {
    name: String,
}

/// A domain's details, with its DNS records.
pub async fn view(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Query(query): Query<NameQuery>,
) -> Response {
    let (set, _) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let Some(domain) = set.mail.domains.iter().find(|d| d.domain == query.name) else {
        return super::not_found().await;
    };
    let dns = std::fs::read_to_string(
        state
            .data_dir
            .join("dns-output")
            .join(format!("{}.txt", domain.domain)),
    )
    .unwrap_or_default();
    page(
        StatusCode::OK,
        DomainPage {
            signed_in: true,
            csrf: session.csrf,
            messages: Vec::new(),
            version: VERSION,
            name: domain.domain.clone(),
            enabled: domain.enabled,
            catch_all: domain.catch_all,
            mailboxes: domain
                .mailboxes
                .iter()
                .filter(|m| m.local_part != "_catchall")
                .count(),
            key_present: crate::apply::keys::key_present(&state.keys_dir, &domain.domain),
            selector: set.settings.dkim_selector.clone(),
            public_hostname: set.settings.public_hostname.clone(),
            dns,
        },
    )
}

/// The add form.
pub async fn new_form(Extension(session): Extension<SessionInfo>) -> Response {
    new_page(session, String::new(), Vec::new(), StatusCode::OK)
}

fn new_page(
    session: SessionInfo,
    name: String,
    messages: Vec<Message>,
    status: StatusCode,
) -> Response {
    page(
        status,
        NewDomainPage {
            signed_in: true,
            csrf: session.csrf,
            messages,
            version: VERSION,
            name,
            min_password: secrets::MIN_PASSWORD_LENGTH,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct NewDomainPost {
    name: String,
    #[serde(default)]
    catch_all: Option<String>,
    #[serde(default)]
    password: String,
    #[serde(default)]
    password2: String,
}

/// Validate the new domain and ask for the confirmation of the plan.
pub async fn new_submit(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<NewDomainPost>,
) -> Response {
    let name = post.name.trim().to_lowercase();
    let back = |text: String| {
        new_page(
            session.clone(),
            name.clone(),
            vec![Message::error(text)],
            StatusCode::BAD_REQUEST,
        )
    };
    let (old, version) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let catch_all = post.catch_all.is_some();
    let mut logins = Vec::new();
    let mut mailboxes = Vec::new();
    if catch_all {
        let password = Secret::new(post.password);
        if password.as_password() != post.password2 {
            return back("The two passwords are not the same.".to_string());
        }
        if let Err(e) = secrets::validate_password(password.as_password()) {
            return back(e);
        }
        let hash = match secrets::hash_mailbox_password(password.as_password()) {
            Ok(h) => h,
            Err(e) => return error(e),
        };
        mailboxes.push(Mailbox {
            local_part: "_catchall".to_string(),
            password_hash: hash,
        });
        logins.push(Login {
            user: format!("_catchall@{name}"),
            password,
        });
    }
    let domain = Domain {
        domain: name.clone(),
        enabled: true,
        catch_all,
        mailboxes,
    };
    let mail = match old.mail.add_domain(&old.settings, domain) {
        Ok(mail) => mail,
        Err(e) => return back(explain(&e.to_string(), &name, &old.settings.l_name)),
    };
    let new = StateSet {
        settings: old.settings.clone(),
        mail,
    };
    let what = format!(
        "A signing key will be created for {name}. The mail server will accept mail for it and \
         keep it until the main server is back. Nothing is changed in DNS: you will be shown the \
         records to publish."
    );
    confirm(&state, &session, old, new, logins, what, version)
}

/// A clearer message for the validation errors a person meets most.
fn explain(error: &str, name: &str, l_name: &str) -> String {
    if name == l_name {
        format!("{name} is the internal domain of the appliance and cannot be a client domain.")
    } else if name.ends_with(".invalid") {
        "A domain ending in .invalid can never receive mail.".to_string()
    } else if error.contains("already exists") {
        format!("{name} already exists.")
    } else {
        format!("This domain name is not valid: {error}")
    }
}

/// Keep a change and show its confirmation page with the plan summary.
#[allow(clippy::too_many_arguments)]
pub(super) fn confirm_with(
    state: &AppState,
    session: &SessionInfo,
    old: StateSet,
    new: StateSet,
    logins: Vec<Login>,
    what: String,
    version: String,
    reveal: Option<(String, Secret)>,
) -> Response {
    let summary = crate::apply::plan::compute_change_set(&old, &new)
        .map(|c| crate::apply::plan::summarize(&crate::apply::plan::build_plan(&c), &c).human)
        .unwrap_or_default();
    let page_what = what.clone();
    state
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            session.id.clone(),
            Pending {
                old,
                new,
                logins,
                what,
                version,
                reveal,
            },
        );
    page(
        StatusCode::OK,
        ConfirmPage {
            signed_in: true,
            csrf: session.csrf.clone(),
            messages: Vec::new(),
            version: VERSION,
            what: page_what,
            summary,
        },
    )
}

fn confirm(
    state: &AppState,
    session: &SessionInfo,
    old: StateSet,
    new: StateSet,
    logins: Vec<Login>,
    what: String,
    version: String,
) -> Response {
    confirm_with(state, session, old, new, logins, what, version, None)
}

/// Apply the change the session confirmed.
pub async fn confirmed(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    let pending = state
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&session.id);
    let Some(pending) = pending else {
        return Redirect::to("/domains").into_response();
    };
    let current_version = current(&state).map(|(_, v)| v).unwrap_or_default();
    if current_version != pending.version {
        return result_message(
            &session,
            "The configuration changed since this change was prepared; nothing was applied. Start again.",
        );
    }
    let _ = pending.what;
    if let Some(reveal) = pending.reveal {
        // Shown once on the result page, if the change is applied.
        state
            .reveal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session.id.clone(), reveal);
    }
    run(
        &state,
        Work::Apply {
            old: Box::new(pending.old),
            new: Box::new(pending.new),
            logins: pending.logins,
        },
    )
    .await
}

/// Run work, then show the result page (Post/Redirect/Get: the result is
/// read back from the journal, so a refresh shows it again).
pub(super) async fn run(state: &AppState, work: Work) -> Response {
    if state.pipeline_busy() {
        return Redirect::to("/result?busy=1").into_response();
    }
    match (state.runner)(work).await {
        Ok(_) => Redirect::to("/result").into_response(),
        Err(_) => Redirect::to("/result?unreachable=1").into_response(),
    }
}

pub(super) fn result_message(session: &SessionInfo, text: &str) -> Response {
    page(
        StatusCode::CONFLICT,
        ResultPage {
            signed_in: true,
            csrf: session.csrf.clone(),
            messages: vec![Message::error(text)],
            version: VERSION,
            result: String::new(),
            ok: false,
            repair: false,
            reveal: None,
        },
    )
}

#[derive(serde::Deserialize, Default)]
pub struct ResultQuery {
    busy: Option<String>,
    unreachable: Option<String>,
}

/// The result of the last apply, from the journal.
pub async fn result(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Query(query): Query<ResultQuery>,
) -> Response {
    if query.busy.is_some() {
        return result_message(
            &session,
            "Another change is being applied. Nothing was done; try again when it ends.",
        );
    }
    if query.unreachable.is_some() {
        return result_message(
            &session,
            "The mail containers could not be reached. Nothing was done.",
        );
    }
    let journal = crate::apply::journal::Journal::new(&state.data_dir);
    let last = journal.applies().ok().and_then(|a| {
        a.into_iter()
            .rev()
            .find_map(|a| a.result().map(str::to_string))
    });
    let result = last.unwrap_or_else(|| "No change was applied yet.".to_string());
    let ok = result.starts_with("Applied and verified") || result.starts_with("Nothing to do");
    let repair = result.contains("rollback failed");
    // A generated password, once, and only after a success.
    let reveal = state
        .reveal
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&session.id)
        .filter(|_| ok)
        .map(|(user, password)| (user, password.as_password().to_string()));
    page(
        StatusCode::OK,
        ResultPage {
            signed_in: true,
            csrf: session.csrf,
            messages: Vec::new(),
            version: VERSION,
            result,
            ok,
            repair,
            reveal,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct EnablePost {
    name: String,
    enabled: String,
}

/// Enable or disable a domain (its mailboxes are kept).
pub async fn enable(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<EnablePost>,
) -> Response {
    let (old, version) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let enabled = post.enabled == "yes";
    let mail = match old
        .mail
        .set_domain_enabled(&post.name, enabled, &old.settings)
    {
        Ok(mail) => mail,
        Err(e) => return error(e),
    };
    let new = StateSet {
        settings: old.settings.clone(),
        mail,
    };
    let what = if enabled {
        format!(
            "{} will accept mail again; its mailboxes are kept.",
            post.name
        )
    } else {
        format!(
            "{} will stop accepting mail; its mailboxes and their stored mail are kept.",
            post.name
        )
    };
    confirm(&state, &session, old, new, Vec::new(), what, version)
}

#[derive(serde::Deserialize)]
pub struct CatchAllPost {
    name: String,
    on: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    password2: String,
}

/// Turn the catch-all on (with its password), off (destructive), or set
/// its password again (`on=password`).
pub async fn catch_all(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<CatchAllPost>,
) -> Response {
    let (old, version) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let on = post.on != "no";
    let mut logins = Vec::new();
    let hash = if on {
        let password = Secret::new(post.password);
        if password.as_password() != post.password2 {
            return result_message(&session, "The two passwords are not the same.");
        }
        if let Err(e) = secrets::validate_password(password.as_password()) {
            return result_message(&session, &e);
        }
        let hash = match secrets::hash_mailbox_password(password.as_password()) {
            Ok(h) => h,
            Err(e) => return error(e),
        };
        logins.push(Login {
            user: format!("_catchall@{}", post.name),
            password,
        });
        Some(hash)
    } else {
        None
    };
    let mail = match old
        .mail
        .set_catch_all(&post.name, on, hash.as_deref(), &old.settings)
    {
        Ok(mail) => mail,
        Err(e) => return error(e),
    };
    let new = StateSet {
        settings: old.settings.clone(),
        mail,
    };
    let what = match post.on.as_str() {
        "no" => format!(
            "The catch-all of {} will be turned off: its mailbox and all the mail stored in it \
             will be deleted.",
            post.name
        ),
        "password" => format!("The catch-all password of {} will be changed.", post.name),
        _ => format!(
            "Mail sent to addresses of {} that have no mailbox will be copied into the catch-all \
             mailbox.",
            post.name
        ),
    };
    confirm(&state, &session, old, new, logins, what, version)
}

/// The delete page: what will be destroyed, and the name to type.
pub async fn delete_page(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Query(query): Query<NameQuery>,
) -> Response {
    let (set, _) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let Some(domain) = set.mail.domains.iter().find(|d| d.domain == query.name) else {
        return super::not_found().await;
    };
    page(
        StatusCode::OK,
        DomainDeletePage {
            signed_in: true,
            csrf: session.csrf,
            messages: Vec::new(),
            version: VERSION,
            name: domain.domain.clone(),
            mailboxes: domain
                .mailboxes
                .iter()
                .filter(|m| m.local_part != "_catchall")
                .count(),
            catch_all: domain.catch_all,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct TypedPost {
    name: String,
    typed: String,
}

/// Delete a domain, once its name was typed.
pub async fn delete(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<TypedPost>,
) -> Response {
    if post.typed.trim() != post.name {
        return result_message(
            &session,
            "The typed name does not match; nothing was deleted.",
        );
    }
    let (old, _) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let mail = match old.mail.remove_domain(&post.name) {
        Ok(mail) => mail,
        Err(e) => return error(e),
    };
    let new = StateSet {
        settings: old.settings.clone(),
        mail,
    };
    run(
        &state,
        Work::Apply {
            old: Box::new(old),
            new: Box::new(new),
            logins: Vec::new(),
        },
    )
    .await
}

/// A new key for a domain whose key is missing (the only way to create a
/// key for an existing domain, ticket E4-08 step 8), once its name was
/// typed. The DNS record must then be replaced.
pub async fn new_key(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<TypedPost>,
) -> Response {
    if post.typed.trim() != post.name {
        return result_message(
            &session,
            "The typed name does not match; no key was created.",
        );
    }
    run(&state, Work::ReplaceKey { domain: post.name }).await
}
