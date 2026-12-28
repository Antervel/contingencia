// The status page (ticket E4-14): the components, the queue, the recent
// logs, the last applies, the conditions that need attention (also as a
// banner on every page), the appliance facts, and the actions: flush the
// queue, re-apply from the state (the repair), check now.
//
// Decision (step 10): no restart buttons in v1. Every restart goes through
// a plan or the repair, so there are fewer ways to break the system; the
// operator guide gives the command-line way.
//
// What comes from the containers is cached for a few seconds and shared by
// every open page, so polling pages do not load the Docker socket.

use super::pages::{BannerFragment, LogsPage, Message, StatusPage, VERSION};
use super::runner::{Done, Work};
use super::{page, AppState, SessionInfo, Shared};
use crate::apply::journal::{Event, Journal};
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Extension;
use std::time::{Duration, Instant};

/// How long a snapshot of the containers is reused.
pub const CACHE: Duration = Duration::from_secs(5);
/// How many log lines are shown.
pub const LOG_LINES: usize = 100;
/// How many applies are listed.
pub const APPLIES: usize = 20;

/// One component.
#[derive(Debug, Clone)]
pub struct Component {
    pub name: &'static str,
    pub running: bool,
    pub healthy: bool,
    pub started: String,
    pub restarts: u64,
    pub version: String,
}

/// The queue: messages waiting for the main server.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    pub count: usize,
    /// The age of the oldest message, in seconds.
    pub oldest: Option<u64>,
    /// Lines of the listing that could not be read.
    pub warnings: usize,
}

/// What the containers said.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub components: Vec<Component>,
    pub queue: Result<Queue, String>,
}

/// The components and the queue.
pub async fn gather<C: DockerControl>(control: &mut C) -> Snapshot {
    let mut components = Vec::new();
    for (name, service) in [
        ("mta", Service::Mta),
        ("imap", Service::Imap),
        ("dkim", Service::Dkim),
        ("webmail", Service::Webmail),
        ("admin", Service::Admin),
    ] {
        match control.inspect(service).await {
            Ok(info) => {
                let label = |k: &str| info.labels.get(k).cloned().unwrap_or_default();
                let revision = label("org.opencontainers.image.revision");
                let created = label("org.opencontainers.image.created");
                let version = match (revision.is_empty(), created.is_empty()) {
                    (true, true) => "not labelled".to_string(),
                    _ => format!("{} {}", &revision[..revision.len().min(12)], created),
                };
                components.push(Component {
                    name,
                    running: info.running,
                    healthy: info.healthy,
                    started: info.started_at.unwrap_or_default(),
                    restarts: info.restart_count,
                    version,
                });
            }
            Err(_) => components.push(Component {
                name,
                running: false,
                healthy: false,
                started: String::new(),
                restarts: 0,
                version: String::new(),
            }),
        }
    }
    Snapshot {
        components,
        queue: queue(control).await,
    }
}

/// The queue from the mail server's machine-readable listing
/// (`postqueue -j`, one JSON object per message). A line that cannot be
/// read is counted as a warning, never ignored.
pub async fn queue<C: DockerControl>(control: &mut C) -> Result<Queue, String> {
    let output = control
        .run_command(Service::Mta, KnownCommand::ListQueue, &[], None)
        .await
        .map_err(|e| e.to_string())?;
    if output.exit_code != 0 {
        return Err(format!(
            "the queue listing failed (exit code {})",
            output.exit_code
        ));
    }
    Ok(parse_queue(
        &output.stdout,
        crate::apply::journal::unix_now(),
    ))
}

/// Parse a `postqueue -j` listing.
pub fn parse_queue(listing: &str, now: u64) -> Queue {
    let mut queue = Queue::default();
    for line in listing.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let arrival = line
            .strip_prefix('{')
            .filter(|_| line.contains("\"queue_id\""))
            .and_then(|_| line.split("\"arrival_time\":").nth(1))
            .and_then(|rest| {
                rest.trim_start()
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
                    .and_then(|n| n.parse::<u64>().ok())
            });
        match arrival {
            Some(time) => {
                queue.count += 1;
                let age = now.saturating_sub(time);
                queue.oldest = Some(queue.oldest.map_or(age, |o| o.max(age)));
            }
            None => queue.warnings += 1,
        }
    }
    queue
}

/// An age in plain units.
pub fn plain_age(seconds: u64) -> String {
    match seconds {
        s if s < 120 => format!("{s} seconds"),
        s if s < 7200 => format!("{} minutes", s / 60),
        s if s < 172_800 => format!("{} hours", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}

/// A condition that needs attention, and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub title: String,
    pub action: String,
}

/// The snapshot, from the cache when it is fresh (shared by all pages).
async fn snapshot(state: &AppState) -> Result<Snapshot, String> {
    let mut cache = state.status_cache.lock().await;
    if let Some((at, value)) = cache.as_ref() {
        if at.elapsed() < CACHE {
            return value.clone();
        }
    }
    let value = match (state.runner)(Work::Status).await {
        Ok(Done::Status(s)) => Ok(*s),
        Ok(_) => Err("unexpected answer".to_string()),
        Err(e) => Err(e),
    };
    *cache = Some((Instant::now(), value.clone()));
    value
}

/// The conditions that need attention.
async fn conditions(state: &AppState, snapshot: &Result<Snapshot, String>) -> Vec<Condition> {
    let mut list = Vec::new();
    let add = |list: &mut Vec<Condition>, title: String, action: &str| {
        list.push(Condition {
            title,
            action: action.to_string(),
        })
    };
    if crate::apply::exec::progress::snapshot().await.inconsistent {
        add(
            &mut list,
            "The system is inconsistent: a rollback failed.".to_string(),
            "Run Re-apply from the saved state.",
        );
    }
    match snapshot {
        Err(_) => add(
            &mut list,
            "The container system cannot be reached.".to_string(),
            "Check that Docker runs and that the admin service can use its socket.",
        ),
        Ok(s) => {
            for c in s.components.iter().filter(|c| c.name != "admin") {
                // A crash loop (ticket E5-02): the restart count is part of
                // the condition, whatever the current state.
                let looping = if c.restarts > 3 {
                    format!(
                        " It restarted {} times: it may be in a restart loop.",
                        c.restarts
                    )
                } else {
                    String::new()
                };
                if !c.running {
                    add(
                        &mut list,
                        format!("The {} component is not running.{looping}", c.name),
                        "Start it with docker compose up (see the operator guide).",
                    );
                } else if !c.healthy {
                    add(
                        &mut list,
                        format!("The {} component is not healthy.{looping}", c.name),
                        "Look at its log below; it may be starting or restarting.",
                    );
                } else if c.restarts > 3 {
                    add(
                        &mut list,
                        format!("The {} component restarted {} times.", c.name, c.restarts),
                        "Look at its log below.",
                    );
                }
            }
            if let Ok(q) = &s.queue {
                if q.warnings > 0 {
                    add(
                        &mut list,
                        format!(
                            "{} lines of the queue listing could not be read.",
                            q.warnings
                        ),
                        "Read the queue with the mail server's tools (operator guide).",
                    );
                }
            }
        }
    }
    let status = state.status.clone();
    let status = status.lock().await;
    let report = status.drift.as_ref().or(status.reconcile.as_ref());
    if let Some(r) = report {
        if !r.invalid_state.is_empty() {
            add(
                &mut list,
                format!("The state file is invalid: {}", r.invalid_state.join("; ")),
                "Correct the file, then run Re-apply.",
            );
        }
        if !r.drift.is_empty() || r.stale_services.is_some() {
            let names: Vec<String> = r.drift.iter().map(|d| d.to_string()).collect();
            add(
                &mut list,
                format!(
                    "The live configuration differs from the saved state{}{}",
                    if names.is_empty() { "" } else { ": " },
                    names.join("; ")
                ),
                "Run Re-apply from the saved state.",
            );
        }
        for d in &r.key_missing {
            add(
                &mut list,
                format!("The signing key of {d} is missing: its mail cannot be signed."),
                "Open the domain page to create a new key.",
            );
        }
        if !r.orphaned_keys.is_empty() {
            add(
                &mut list,
                format!("Keys with no domain: {}.", r.orphaned_keys.join(", ")),
                "They are never deleted automatically; delete them by hand if they are not needed.",
            );
        }
        if !r.orphaned_mail.is_empty() {
            add(
                &mut list,
                format!(
                    "Mail data of mailboxes that do not exist: {}.",
                    r.orphaned_mail.join(", ")
                ),
                "Never deleted automatically; the operator guide shows how to delete it.",
            );
        }
    }
    drop(status);
    let pending = std::fs::read_to_string(crate::apply::delete::pending_file_path(&state.data_dir))
        .unwrap_or_default();
    let pending = pending.lines().filter(|l| !l.trim().is_empty()).count();
    if pending > 0 {
        add(
            &mut list,
            format!("{pending} mailbox deletions are not finished."),
            "Run Re-apply to finish them.",
        );
    }
    if state.pipeline_busy() {
        add(
            &mut list,
            "A change is being applied now.".to_string(),
            "Wait for it to end.",
        );
    }
    list
}

/// One apply of the journal, for the list.
#[derive(Debug, Clone)]
pub struct ApplyView {
    pub time: String,
    pub what: String,
    pub result: String,
}

fn last_applies(state: &AppState) -> Vec<ApplyView> {
    let journal = Journal::new(&state.data_dir);
    let mut applies: Vec<ApplyView> = journal
        .applies()
        .unwrap_or_default()
        .into_iter()
        .rev()
        .take(APPLIES)
        .map(|a| {
            let what = a
                .records
                .iter()
                .find_map(|r| match &r.event {
                    Event::Begin { summary, .. } => Some(summary.clone()),
                    Event::ReconcileBegin => Some("Re-apply from the saved state".to_string()),
                    _ => None,
                })
                .unwrap_or_default();
            ApplyView {
                time: a
                    .records
                    .first()
                    .map(|r| r.time.clone())
                    .unwrap_or_default(),
                what,
                result: a
                    .result()
                    .map(str::to_string)
                    .unwrap_or_else(|| "did not finish".to_string()),
            }
        })
        .collect();
    applies.retain(|a| !a.what.is_empty() || a.result != "did not finish");
    applies
}

/// The status page.
pub async fn show(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    render(&state, &session, Vec::new()).await
}

async fn render(state: &AppState, session: &SessionInfo, messages: Vec<Message>) -> Response {
    let snap = snapshot(state).await;
    let conditions = conditions(state, &snap).await;
    let (components, queue_text, reachable) = match &snap {
        Ok(s) => {
            let queue_text = match &s.queue {
                Ok(q) if q.count == 0 => "No message is waiting for the main server.".to_string(),
                Ok(q) => format!(
                    "{} messages are waiting for the main server; the oldest has waited {}. They \
                     are delivered when it returns.",
                    q.count,
                    plain_age(q.oldest.unwrap_or(0))
                ),
                Err(e) => format!("The queue could not be read: {e}"),
            };
            (s.components.clone(), queue_text, true)
        }
        Err(_) => (
            Vec::new(),
            "Unknown: the container system cannot be reached.".to_string(),
            false,
        ),
    };
    let facts = super::domains::current(state).ok().map(|(set, _)| {
        let mailboxes: usize = set
            .mail
            .domains
            .iter()
            .map(|d| {
                d.mailboxes
                    .iter()
                    .filter(|m| m.local_part != "_catchall")
                    .count()
            })
            .sum();
        vec![
            (
                "Public host name".to_string(),
                set.settings.public_hostname.clone(),
            ),
            ("Main mail server".to_string(), set.settings.main.clone()),
            (
                "Queue lifetime".to_string(),
                format!("{} days", set.settings.queue_lifetime_days),
            ),
            (
                "Recipient policy".to_string(),
                if set.settings.accept_any_recipient {
                    "any address in a client domain".to_string()
                } else {
                    "listed mailboxes and catch-all domains only".to_string()
                },
            ),
            ("Domains".to_string(), set.mail.domains.len().to_string()),
            ("Mailboxes".to_string(), mailboxes.to_string()),
            ("Admin version".to_string(), VERSION.to_string()),
        ]
    });
    page(
        StatusCode::OK,
        StatusPage {
            signed_in: true,
            csrf: session.csrf.clone(),
            messages,
            version: VERSION,
            conditions,
            checked_at: crate::apply::journal::now_rfc3339(),
            components,
            reachable,
            queue_text,
            applies: last_applies(state),
            facts: facts.unwrap_or_default(),
        },
    )
}

/// The banner of every page: the conditions, briefly (loaded by the page
/// script; a page without the script shows the Status link only).
pub async fn banner(State(state): State<Shared>) -> Response {
    let snap = snapshot(&state).await;
    let conditions = conditions(&state, &snap).await;
    page(
        StatusCode::OK,
        BannerFragment {
            count: conditions.len(),
        },
    )
}

#[derive(serde::Deserialize)]
pub struct LogsQuery {
    #[serde(default)]
    service: String,
}

/// The recent log of a component, escaped, without the setup code.
pub async fn logs(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
    Query(query): Query<LogsQuery>,
) -> Response {
    let service = match query.service.as_str() {
        "imap" => Service::Imap,
        "dkim" => Service::Dkim,
        _ => Service::Mta,
    };
    let text = match (state.runner)(Work::Logs {
        service,
        lines: LOG_LINES,
    })
    .await
    {
        Ok(Done::Logs(Ok(text))) => filter_log(&text),
        Ok(Done::Logs(Err(e))) => format!("The log could not be read: {e}"),
        _ => "The container system cannot be reached.".to_string(),
    };
    page(
        StatusCode::OK,
        LogsPage {
            signed_in: true,
            csrf: session.csrf,
            messages: Vec::new(),
            version: VERSION,
            service: service.name().to_string(),
            text,
        },
    )
}

/// A log without the one-time setup code, cut to a bounded size.
pub fn filter_log(text: &str) -> String {
    let mut out: String = text
        .lines()
        .filter(|l| !l.contains("setup code"))
        .collect::<Vec<_>>()
        .join("\n");
    if out.len() > 64 * 1024 {
        let cut = out.len() - 64 * 1024;
        let cut = (cut..out.len())
            .find(|i| out.is_char_boundary(*i))
            .unwrap_or(0);
        out = out[cut..].to_string();
    }
    out
}

/// Flush the queue: deliver what can be delivered now; nothing is deleted.
pub async fn flush(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    if state.pipeline_busy() {
        return render(
            &state,
            &session,
            vec![Message::error(
                "A change is being applied; try again when it ends.",
            )],
        )
        .await;
    }
    let message = match (state.runner)(Work::Flush).await {
        Ok(Done::Flushed(Some(n))) => Message::ok(format!(
            "The queue was flushed; {n} messages are still waiting."
        )),
        Ok(Done::Flushed(None)) => Message::ok("The queue was flushed."),
        _ => Message::error("The container system cannot be reached."),
    };
    let journal = Journal::new(&state.data_dir);
    let id = crate::apply::exec::pipeline::Executor::new_id();
    let _ = journal.record(&id, Event::End(format!("queue flush: {}", message.text)));
    state.status_cache.lock().await.take();
    render(&state, &session, vec![message]).await
}

/// Re-apply from the saved state (the repair): the reconcile on demand.
pub async fn reapply(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    if state.pipeline_busy() {
        return render(
            &state,
            &session,
            vec![Message::error(
                "A change is being applied; try again when it ends.",
            )],
        )
        .await;
    }
    match (state.runner)(Work::Reconcile).await {
        Ok(Done::Reconciled(report)) => {
            let ok = report.consistent();
            let summary = report.summary();
            let status = state.status.clone();
            let mut status = status.lock().await;
            status.reconcile = Some(*report.clone());
            status.drift = Some(*report);
            status.reconciled_at = Some(crate::apply::journal::now_rfc3339());
            drop(status);
            state.status_cache.lock().await.take();
            let message = if ok {
                Message::ok(format!("Re-applied from the saved state: {summary}."))
            } else {
                Message::error(format!("The re-apply did not succeed: {summary}."))
            };
            render(&state, &session, vec![message]).await
        }
        _ => {
            render(
                &state,
                &session,
                vec![Message::error("The container system cannot be reached.")],
            )
            .await
        }
    }
}

/// Check now: the drift check, read-only.
pub async fn check(
    State(state): State<Shared>,
    Extension(session): Extension<SessionInfo>,
) -> Response {
    match (state.runner)(Work::CheckDrift).await {
        Ok(Done::Reconciled(report)) if report.busy() => {
            render(
                &state,
                &session,
                vec![Message::error(
                    "A change is being applied: check again when it ends.",
                )],
            )
            .await
        }
        Ok(Done::Reconciled(report)) => {
            let summary = if report.drift.is_empty() && report.stale_services.is_none() {
                "No drift found.".to_string()
            } else {
                "Drift found; see the conditions.".to_string()
            };
            let status = state.status.clone();
            let mut status = status.lock().await;
            status.drift = Some(*report);
            status.drift_checked_at = Some(crate::apply::journal::now_rfc3339());
            drop(status);
            state.status_cache.lock().await.take();
            render(&state, &session, vec![Message::ok(summary)]).await
        }
        _ => Redirect::to("/status").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_queue_listing_is_counted_and_odd_lines_are_warnings() {
        let listing = r#"{"queue_name": "deferred", "queue_id": "A1", "arrival_time": 1000, "message_size": 10}
{"queue_name": "active", "queue_id": "B2", "arrival_time": 4000, "message_size": 10}
garbage
"#;
        let q = parse_queue(listing, 5000);
        assert_eq!(q.count, 2);
        assert_eq!(q.oldest, Some(4000));
        assert_eq!(q.warnings, 1);
        assert_eq!(parse_queue("", 5000).count, 0);
    }

    #[test]
    fn ages_are_in_plain_units() {
        assert_eq!(plain_age(30), "30 seconds");
        assert_eq!(plain_age(600), "10 minutes");
        assert_eq!(plain_age(36_000), "10 hours");
        assert_eq!(plain_age(864_000), "10 days");
    }

    #[test]
    fn the_setup_code_never_reaches_the_log_page() {
        let log = "starting\nINFO setup code: ABCD (needed once)\nlistening\n";
        let shown = filter_log(log);
        assert!(!shown.contains("ABCD"));
        assert!(shown.contains("listening"));
    }
}
