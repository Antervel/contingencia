// The mailboxes pages (ticket E4-13): a domain's mailboxes (search and
// pages for large lists), add, change a password (a generated password is
// shown once), delete, and the bulk edit with its preview.
//
// Between the preview and the confirmation the parsed list (with its
// passwords) stays in the service's memory, under a random one-time token
// bound to the session and to the state version, for at most
// PREVIEW_LIFETIME; the confirmation carries only the token. A preview is
// erased when used, when it expires, or when the session makes another.

use super::bulk;
use super::domains::{confirm_with, current, result_message, run};
use super::pages::{BulkPage, BulkPreviewPage, MailboxesPage, Message, VERSION};
use super::runner::Work;
use super::{page, AppState, SessionInfo, Shared};
use crate::apply::plan::StateSet;
use crate::apply::verify::Login;
use crate::secrets::{self, Secret};
use crate::state::{Domain, Mailbox};
use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Extension;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Mailboxes shown per page.
pub const PAGE_SIZE: usize = 100;
/// How long a bulk preview can be confirmed.
pub const PREVIEW_LIFETIME: Duration = Duration::from_secs(600);

/// A bulk preview waiting for its confirmation.
pub struct Preview {
    session: String,
    version: String,
    old: StateSet,
    new: StateSet,
    logins: Vec<Login>,
    diff: bulk::Diff,
    created: Instant,
}

fn domain_of<'a>(set: &'a StateSet, name: &str) -> Option<&'a Domain> {
    set.mail.domains.iter().find(|d| d.domain == name)
}

fn error(e: impl std::fmt::Display) -> Response {
    axum::response::IntoResponse::into_response(super::AppError(anyhow::anyhow!("{e}")))
}

#[derive(serde::Deserialize)]
pub struct ListQuery {
    domain: String,
    #[serde(default)]
    q: String,
    #[serde(default)]
    page: usize,
}

/// A domain's mailboxes: nothing secret, the catch-all apart.
pub async fn list(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Query(query): Query<ListQuery>,
) -> Response {
    show_list(&state, &session, &query, Vec::new(), StatusCode::OK)
}

fn show_list(
    state: &AppState,
    session: &SessionInfo,
    query: &ListQuery,
    messages: Vec<Message>,
    status: StatusCode,
) -> Response {
    let (set, _) = match current(state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let Some(domain) = domain_of(&set, &query.domain) else {
        return error("no such domain");
    };
    let filter = query.q.trim().to_lowercase();
    let mut names: Vec<String> = domain
        .mailboxes
        .iter()
        .map(|m| m.local_part.clone())
        .filter(|l| l != "_catchall")
        .filter(|l| filter.is_empty() || l.contains(&filter))
        .collect();
    names.sort();
    let total = names.len();
    let pages = total.div_ceil(PAGE_SIZE).max(1);
    let current_page = query.page.min(pages - 1);
    let shown = names
        .into_iter()
        .skip(current_page * PAGE_SIZE)
        .take(PAGE_SIZE)
        .collect();
    page(
        status,
        MailboxesPage {
            signed_in: true,
            csrf: session.csrf.clone(),
            messages,
            version: VERSION,
            domain: domain.domain.clone(),
            catch_all: domain.catch_all,
            names: shown,
            total,
            q: query.q.clone(),
            page: current_page,
            pages,
            min_password: secrets::MIN_PASSWORD_LENGTH,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct PasswordPost {
    domain: String,
    local_part: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    password2: String,
    /// Let the service generate the password (shown once).
    #[serde(default)]
    generate: Option<String>,
}

/// The password of a form: typed twice, or generated.
fn chosen_password(post: &PasswordPost) -> Result<(Secret, bool), String> {
    if post.generate.is_some() {
        return Ok((Secret::new(secrets::generate_mailbox_password()), true));
    }
    if post.password != post.password2 {
        return Err("The two passwords are not the same.".to_string());
    }
    secrets::validate_password(&post.password)?;
    Ok((Secret::new(post.password.clone()), false))
}

/// Add a mailbox (the plan is confirmed first).
pub async fn add(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<PasswordPost>,
) -> Response {
    mailbox_change(&state, &session, post, true)
}

/// Change a mailbox's password (the plan is confirmed first).
pub async fn change_password(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<PasswordPost>,
) -> Response {
    mailbox_change(&state, &session, post, false)
}

fn mailbox_change(
    state: &AppState,
    session: &SessionInfo,
    post: PasswordPost,
    add: bool,
) -> Response {
    let local_part = post.local_part.trim().to_lowercase();
    let query = ListQuery {
        domain: post.domain.clone(),
        q: String::new(),
        page: 0,
    };
    let refuse = |text: String| {
        show_list(
            state,
            session,
            &query,
            vec![Message::error(text)],
            StatusCode::BAD_REQUEST,
        )
    };
    if local_part == "_catchall" {
        return refuse("The catch-all mailbox is managed on the domain page.".to_string());
    }
    let (password, generated) = match chosen_password(&post) {
        Ok(p) => p,
        Err(e) => return refuse(e),
    };
    let (old, version) = match current(state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let hash = match secrets::hash_mailbox_password(password.as_password()) {
        Ok(h) => h,
        Err(e) => return error(e),
    };
    let mail = if add {
        old.mail.add_mailbox(
            &old.settings,
            &post.domain,
            Mailbox {
                local_part: local_part.clone(),
                password_hash: hash,
            },
        )
    } else {
        old.mail
            .change_mailbox_password(&post.domain, &local_part, hash)
    };
    let mail = match mail {
        Ok(mail) => mail,
        Err(e) => return refuse(e.to_string()),
    };
    let address = format!("{local_part}@{}", post.domain);
    let what = if add {
        format!(
            "The mailbox {address} will be created: its copy rule and its sending permission are \
             added; the mail server and the mailbox server reload."
        )
    } else {
        format!("The password of {address} will be changed; the mailbox server reloads.")
    };
    let reveal = generated.then(|| {
        (
            address.clone(),
            Secret::new(password.as_password().to_string()),
        )
    });
    let new = StateSet {
        settings: old.settings.clone(),
        mail,
    };
    let logins = vec![Login {
        user: address,
        password,
    }];
    confirm_with(state, session, old, new, logins, what, version, reveal)
}

#[derive(serde::Deserialize)]
pub struct DeletePost {
    domain: String,
    local_part: String,
    #[serde(default)]
    confirm: Option<String>,
}

/// Delete a mailbox: the checkbox stating the effect must be ticked.
pub async fn delete(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<DeletePost>,
) -> Response {
    if post.confirm.is_none() {
        return result_message(
            &session,
            "Tick the box that confirms the stored mail will be destroyed; nothing was deleted.",
        );
    }
    let (old, _) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let mail = match old.mail.remove_mailbox(&post.domain, &post.local_part) {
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

#[derive(serde::Deserialize)]
pub struct BulkQuery {
    domain: String,
    #[serde(default)]
    prefill: Option<String>,
}

/// The bulk page; with `prefill`, the current addresses with empty
/// passwords (keep the current passwords).
pub async fn bulk_page(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Query(query): Query<BulkQuery>,
) -> Response {
    let (set, _) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let Some(domain) = domain_of(&set, &query.domain) else {
        return error("no such domain");
    };
    let text = if query.prefill.is_some() {
        let mut names: Vec<&str> = domain
            .mailboxes
            .iter()
            .map(|m| m.local_part.as_str())
            .filter(|l| *l != "_catchall")
            .collect();
        names.sort();
        let mut text = String::new();
        for name in names {
            text.push_str(name);
            text.push_str(",\n");
        }
        text
    } else {
        String::new()
    };
    bulk_form(&session, &domain.domain, text, Vec::new(), StatusCode::OK)
}

fn bulk_form(
    session: &SessionInfo,
    domain: &str,
    text: String,
    messages: Vec<Message>,
    status: StatusCode,
) -> Response {
    page(
        status,
        BulkPage {
            signed_in: true,
            csrf: session.csrf.clone(),
            messages,
            version: VERSION,
            domain: domain.to_string(),
            text,
            max_lines: bulk::MAX_LINES,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct BulkPost {
    domain: String,
    text: String,
}

/// Parse and preview a bulk list. The passwords stay in memory under a
/// one-time token; the preview page shows none.
pub async fn bulk_preview(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<BulkPost>,
) -> Response {
    let (old, version) = match current(&state) {
        Ok(c) => c,
        Err(e) => return error(e),
    };
    let Some(domain) = domain_of(&old, &post.domain) else {
        return error("no such domain");
    };
    let existing: BTreeSet<String> = domain
        .mailboxes
        .iter()
        .map(|m| m.local_part.clone())
        .collect();
    let lines = match bulk::parse(&post.text, &post.domain, &existing) {
        Ok(lines) => lines,
        Err(problems) => {
            let messages = problems
                .into_iter()
                .map(|p| {
                    if p.line == 0 {
                        Message::error(p.message)
                    } else {
                        Message::error(format!("Line {}: {}", p.line, p.message))
                    }
                })
                .collect();
            return bulk_form(
                &session,
                &post.domain,
                post.text,
                messages,
                StatusCode::BAD_REQUEST,
            );
        }
    };
    let diff = bulk::diff(&lines, &existing);
    // The new state: the listed mailboxes (new hashes for the listed
    // passwords, the current hash kept otherwise) plus the catch-all.
    let mut mailboxes: Vec<Mailbox> = domain
        .mailboxes
        .iter()
        .filter(|m| m.local_part == "_catchall")
        .cloned()
        .collect();
    let mut logins = Vec::new();
    for line in lines {
        let hash = match &line.password {
            Some(p) => match secrets::hash_mailbox_password(p.as_password()) {
                Ok(h) => h,
                Err(e) => return error(e),
            },
            None => domain
                .mailboxes
                .iter()
                .find(|m| m.local_part == line.local_part)
                .map(|m| m.password_hash.clone())
                .unwrap_or_default(),
        };
        mailboxes.push(Mailbox {
            local_part: line.local_part.clone(),
            password_hash: hash,
        });
        if let Some(password) = line.password {
            logins.push(Login {
                user: format!("{}@{}", line.local_part, post.domain),
                password,
            });
        }
    }
    let mut new = old.clone();
    if let Some(d) = new
        .mail
        .domains
        .iter_mut()
        .find(|d| d.domain == post.domain)
    {
        d.mailboxes = mailboxes;
    }
    if let Err(e) = new.mail.validate(&new.settings) {
        return bulk_form(
            &session,
            &post.domain,
            post.text,
            vec![Message::error(e.to_string())],
            StatusCode::BAD_REQUEST,
        );
    }
    let summary = crate::apply::plan::compute_change_set(&old, &new)
        .map(|c| crate::apply::plan::summarize(&crate::apply::plan::build_plan(&c), &c).human)
        .unwrap_or_default();
    // About 5 s for the reloads and checks, and the hashing of the changed
    // passwords (about 5 ms each).
    let seconds = 5 + (diff.created.len() + diff.changed.len()) / 200;
    let token = super::session::random_token();
    {
        let mut previews = state.previews.lock().unwrap_or_else(|e| e.into_inner());
        previews.retain(|_, p| p.session != session.id && p.created.elapsed() < PREVIEW_LIFETIME);
        previews.insert(
            token.clone(),
            Preview {
                session: session.id.clone(),
                version,
                old,
                new,
                logins,
                diff: diff.clone(),
                created: Instant::now(),
            },
        );
    }
    page(
        StatusCode::OK,
        BulkPreviewPage {
            signed_in: true,
            csrf: session.csrf.clone(),
            messages: Vec::new(),
            version: VERSION,
            domain: post.domain,
            token,
            created: diff.created,
            changed: diff.changed,
            deleted: diff.deleted,
            unchanged: diff.unchanged.len(),
            summary,
            seconds,
        },
    )
}

#[derive(serde::Deserialize)]
pub struct BulkConfirm {
    token: String,
    /// The number of mailboxes that will be deleted, typed (when any).
    #[serde(default)]
    deletions: String,
}

/// Confirm a bulk preview: its token, its session, its time, the typed
/// number of deletions, and the state version from the preview.
pub async fn bulk_confirm(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Form(post): Form<BulkConfirm>,
) -> Response {
    let preview = {
        let mut previews = state.previews.lock().unwrap_or_else(|e| e.into_inner());
        match previews.get(&post.token) {
            Some(p) if p.session == session.id => previews.remove(&post.token),
            _ => None,
        }
    };
    let Some(preview) = preview.filter(|p| p.created.elapsed() < PREVIEW_LIFETIME) else {
        return result_message(
            &session,
            "This preview is not valid any more; please preview again.",
        );
    };
    if !preview.diff.deleted.is_empty()
        && post.deletions.trim() != preview.diff.deleted.len().to_string()
    {
        return result_message(
            &session,
            "The number of mailboxes to delete was not typed correctly; nothing was applied.",
        );
    }
    let now = current(&state).map(|(_, v)| v).unwrap_or_default();
    if now != preview.version {
        return result_message(
            &session,
            "The mailboxes changed since the preview; please preview again.",
        );
    }
    // The apply's counts must equal the preview's.
    if let Ok(changes) = crate::apply::plan::compute_change_set(&preview.old, &preview.new) {
        use crate::apply::plan::change::Change;
        let count = |f: fn(&Change) -> bool| changes.changes.iter().filter(|c| f(c)).count();
        let created = count(|c| matches!(c, Change::MailboxAdded { .. }));
        let deleted = count(|c| matches!(c, Change::MailboxRemoved { .. }));
        if created != preview.diff.created.len() || deleted != preview.diff.deleted.len() {
            tracing::error!(
                created,
                deleted,
                "the bulk apply does not match its preview"
            );
            return result_message(
                &session,
                "The change does not match the preview; nothing was applied.",
            );
        }
    }
    run(
        &state,
        Work::Apply {
            old: Box::new(preview.old),
            new: Box::new(preview.new),
            logins: preview.logins,
        },
    )
    .await
}
