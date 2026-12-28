#![allow(dead_code)]
// Reconciliation and drift detection (ticket E4-09, parts B and C).
//
// The state file is the commit point and the single source of truth.
// On every start (before the interface accepts a change), and on the
// "re-apply" and "repair" actions, the reconcile:
//   1. finishes an interrupted commit from the staged state files (the
//      journal says "commit-begin" without "commit"), so the state on
//      disk is either the old or the new one, never a mix;
//   2. loads and validates the state files; an invalid (hand-edited)
//      state stops it with the list of problems and changes nothing;
//   3. renders the generated set from the state and compares it with
//      the live files, byte for byte;
//   4. with no difference, verifies the whole state against the running
//      services (a service running with stale configuration is drift);
//   5. with a difference (or stale services), makes the live files and
//      services match the state through the same job as a normal apply
//      (stage, pre-check, snapshot, swap, reload, verify); a failure is
//      reported and marks the system inconsistent, never rolled back to
//      a half state;
//   6. finishes the pending mailbox-data deletions (never for a mailbox
//      present in the state);
//   7. removes the leftovers of dead applies (staging folders,
//      temporary files);
//   8. reports, and never acts on, a missing key, an orphaned key, and
//      orphaned mail data.
// It never creates, replaces or deletes a key, never deletes mail data
// that is not on the pending list, and never writes a state file
// (except finishing the commit an apply had already begun).
//
// The drift check runs steps 2 to 4 and 8 without writing anything.

use crate::apply::exec::pipeline::{state_id, walk_files, Executor, Job, STAGING_PREFIX};
use crate::apply::exec::result::ApplyResult;
use crate::apply::journal::Event;
use crate::apply::plan::steps::{Action, Plan, Step, Target};
use crate::apply::plan::StateSet;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use crate::render::{self, RenderedSet};
use crate::state::{Mail, Settings};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// How a live generated file differs from the render of the state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDrift {
    /// The file differs; the line counts of the live file and of the
    /// render (names and counts only, never the content).
    Changed {
        path: String,
        live_lines: usize,
        rendered_lines: usize,
    },
    /// The render has the file; the volume does not.
    Missing { path: String },
    /// The volume has a file in a generated folder the render does not.
    Extra { path: String },
}

impl Report {
    /// The check did not run: an apply held the lock.
    pub fn busy(&self) -> bool {
        matches!(self.repair, Some(ApplyResult::Refused { .. }))
    }
}

impl FileDrift {
    pub fn path(&self) -> &str {
        match self {
            FileDrift::Changed { path, .. }
            | FileDrift::Missing { path }
            | FileDrift::Extra { path } => path,
        }
    }
}

impl std::fmt::Display for FileDrift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileDrift::Changed {
                path,
                live_lines,
                rendered_lines,
            } => write!(
                f,
                "{path} differs ({live_lines} lines live, {rendered_lines} in the state)"
            ),
            FileDrift::Missing { path } => write!(f, "{path} is missing"),
            FileDrift::Extra { path } => write!(f, "{path} is not part of the state"),
        }
    }
}

/// What a reconcile or a drift check found (and, for a reconcile,
/// did). Shown on the status page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// No state files at all: the first run, before the setup.
    pub first_run: bool,
    /// The state files are invalid (a hand edit): the problems. Nothing
    /// was changed.
    pub invalid_state: Vec<String>,
    /// The last apply did not finish: the step it reached.
    pub interrupted: Option<String>,
    /// The interrupted apply had begun its commit, and the reconcile
    /// finished it from the staged state files.
    pub commit_finished: bool,
    /// The generated files that differ from the state.
    pub drift: Vec<FileDrift>,
    /// The running services do not match the files (the verification
    /// of the whole state failed): the reason.
    pub stale_services: Option<String>,
    /// The result of making the live system match the state, when it
    /// had to.
    pub repair: Option<ApplyResult>,
    /// Pending mailbox-data deletions finished, and the warnings of
    /// those that failed (they stay on the list).
    pub deletions_done: usize,
    pub deletion_warnings: Vec<String>,
    /// Leftovers of dead applies removed (staging folders, temporary
    /// files).
    pub leftovers_removed: Vec<String>,
    /// Domains of the state with no key: mail for them cannot be
    /// signed (critical; a new key only by the explicit action).
    pub key_missing: Vec<String>,
    /// Key folders with no domain in the state (never deleted
    /// automatically).
    pub orphaned_keys: Vec<String>,
    /// Mail directories of mailboxes not in the state and not pending
    /// deletion (never deleted automatically).
    pub orphaned_mail: Vec<String>,
}

impl Report {
    /// The live system matches the state (nothing to report as drift or
    /// failure; the key and orphan conditions are reported apart).
    pub fn consistent(&self) -> bool {
        self.invalid_state.is_empty()
            && !self.first_run
            && match &self.repair {
                Some(result) => result.is_applied_and_verified(),
                None => self.drift.is_empty() && self.stale_services.is_none(),
            }
    }

    /// One line for the journal.
    pub fn summary(&self) -> String {
        if self.first_run {
            return "first run: no state files".to_string();
        }
        if !self.invalid_state.is_empty() {
            return format!("invalid state: {}", self.invalid_state.join("; "));
        }
        let mut parts = Vec::new();
        if let Some(step) = &self.interrupted {
            parts.push(format!("interrupted apply at {step}"));
        }
        if self.commit_finished {
            parts.push("finished its commit".to_string());
        }
        if !self.drift.is_empty() {
            parts.push(format!("{} files differed", self.drift.len()));
        }
        if self.stale_services.is_some() {
            parts.push("services were stale".to_string());
        }
        match &self.repair {
            Some(result) => parts.push(format!("repair: {result}")),
            None => parts.push("nothing to fix".to_string()),
        }
        if self.deletions_done > 0 {
            parts.push(format!("{} pending deletions done", self.deletions_done));
        }
        if !self.leftovers_removed.is_empty() {
            parts.push(format!(
                "{} leftovers removed",
                self.leftovers_removed.len()
            ));
        }
        if !self.key_missing.is_empty() {
            parts.push(format!("key missing: {}", self.key_missing.join(", ")));
        }
        if !self.orphaned_keys.is_empty() {
            parts.push(format!("orphaned keys: {}", self.orphaned_keys.join(", ")));
        }
        if !self.orphaned_mail.is_empty() {
            parts.push(format!(
                "{} orphaned mail directories",
                self.orphaned_mail.len()
            ));
        }
        parts.join("; ")
    }
}

impl Executor {
    /// Reconcile the live system with the state file (ticket E4-09,
    /// part B). Holds the apply lock, so no apply runs meanwhile.
    pub async fn reconcile<C: DockerControl>(&self, control: &mut C) -> Report {
        let Some(_lock) =
            crate::apply::exec::lock::acquire(crate::apply::exec::lock::LOCK_TIMEOUT).await
        else {
            return Report {
                repair: Some(ApplyResult::Refused {
                    reason: "another apply is running".to_string(),
                }),
                ..Report::default()
            };
        };
        let id = Executor::new_id();
        // The last apply, read before this reconcile records anything: an
        // apply that did not finish, and that no later reconcile handled.
        let unfinished = self.journal.applies().ok().and_then(|applies| {
            let index = applies.iter().rposition(|a| a.states().is_some())?;
            let handled = applies[index + 1..].iter().any(|later| {
                later
                    .records
                    .iter()
                    .any(|r| matches!(r.event, Event::Reconciled(_)))
            });
            (!handled).then(|| applies[index].clone())
        });
        let _ = self.journal.rotate();
        let _ = self.journal.record(&id, Event::ReconcileBegin);
        let mut report = Report::default();

        // 1. An interrupted apply, and its commit.
        if let Some(last) = unfinished {
            if !last.finished() {
                report.interrupted = Some(last.last_step().unwrap_or("begin").to_string());
                let commit_begun = last
                    .records
                    .iter()
                    .any(|r| matches!(r.event, Event::CommitBegin(_)));
                if commit_begun && !last.committed() {
                    let staging = self
                        .volume_root
                        .join(format!("{STAGING_PREFIX}{}", last.id));
                    match self.finish_commit(&staging) {
                        Ok(()) => {
                            report.commit_finished = true;
                            let new_state = last.states().map(|(_, n)| n.to_string());
                            let _ = self
                                .journal
                                .record(&last.id, Event::Commit(new_state.unwrap_or_default()));
                        }
                        Err(e) => report.invalid_state.push(e),
                    }
                }
            }
        }

        // 2-4 and 8: load, compare, check.
        let state = match self.examine(control, &mut report).await {
            Some(state) => state,
            None => {
                let _ = self
                    .journal
                    .record(&id, Event::Reconciled(report.summary()));
                return report;
            }
        };

        // 7. Leftovers of dead applies.
        report.leftovers_removed = self.remove_leftovers();

        // 5. Make the live system match the state.
        if !report.drift.is_empty() || report.stale_services.is_some() {
            let keys = crate::apply::keys::signing_keys(&state, &self.keys_dir);
            let new_set = render::render_set(&state.settings, &state.mail, &keys);
            let old_set = self.live_set();
            let plan = repair_plan(&report.drift, report.stale_services.is_some());
            let job = Job {
                id: id.clone(),
                old_set,
                new_set,
                plan,
                state: &state,
                commit: false,
                pending: Vec::new(),
                created_keys: Vec::new(),
                logins: &[],
                roll_back: false,
            };
            let result = self.execute(control, job).await;
            if result.is_applied_and_verified() {
                self.progress.lock().await.set_inconsistent(false);
            }
            report.repair = Some(result);
        } else if !report.invalid_state.is_empty() {
            // A commit that could not be finished: reported, nothing more.
        } else {
            self.progress.lock().await.set_inconsistent(false);
        }

        // 6. The pending deletions (the safety check is in
        //    delete_pending: never a mailbox present in the state).
        let pending = read_pending(&self.volume_root);
        if !pending.is_empty() {
            let outcome =
                crate::apply::delete::delete_pending(control, &self.volume_root, &state, &pending)
                    .await;
            report.deletions_done = pending.len() - outcome.warnings.len();
            report.deletion_warnings = outcome.warnings;
        }
        // The orphaned mail is listed after the deletions finished.
        report.orphaned_mail = self.orphaned_mail(control, &state).await;

        let _ = self
            .journal
            .record(&id, Event::Reconciled(report.summary()));
        report
    }

    /// The drift check (ticket E4-09, part C): compare and check, write
    /// nothing. A check that overlapped an apply compared the new files
    /// with the old state and reported a drift that was not there, shown
    /// until the next check (ticket E5-06). The check does not take the
    /// apply lock (the pages refuse a change while it is held); instead its
    /// result is dropped as busy (see `Report::busy`) when the journal shows
    /// an apply in progress at its start, or was written meanwhile. The
    /// callers then keep the last report.
    pub async fn check_drift<C: DockerControl>(&self, control: &mut C) -> Report {
        let busy = || Report {
            repair: Some(ApplyResult::Refused {
                reason: "another apply is running".to_string(),
            }),
            ..Report::default()
        };
        if self.journal.in_progress() {
            return busy();
        }
        let before = self.journal.mark();
        let mut report = Report::default();
        if let Some(state) = self.examine(control, &mut report).await {
            report.orphaned_mail = self.orphaned_mail(control, &state).await;
        }
        if self.journal.mark() != before {
            return busy();
        }
        report
    }

    /// Load and validate the state, compare the live files with its
    /// render, verify the running services when the files match, and
    /// check the keys. Writes nothing. None when there is no valid
    /// state to reconcile to.
    async fn examine<C: DockerControl>(
        &self,
        control: &mut C,
        report: &mut Report,
    ) -> Option<StateSet> {
        let state = match self.load_state() {
            Ok(Some(state)) => state,
            Ok(None) => {
                report.first_run = true;
                return None;
            }
            Err(problems) => {
                report.invalid_state = problems;
                return None;
            }
        };
        let keys = crate::apply::keys::signing_keys(&state, &self.keys_dir);
        let rendered = render::render_set(&state.settings, &state.mail, &keys);
        let live = self.live_set();
        report.drift = compare(&live, &rendered);
        if report.drift.is_empty() {
            if let Err(reason) = crate::apply::verify::verify(control, &live, &rendered, &[]).await
            {
                report.stale_services = Some(reason);
            }
        }
        let (missing, orphaned) = self.key_conditions(&state);
        report.key_missing = missing;
        report.orphaned_keys = orphaned;
        Some(state)
    }

    /// The state files: None when neither exists (the first run), the
    /// list of problems when they cannot be read or are invalid.
    fn load_state(&self) -> Result<Option<StateSet>, Vec<String>> {
        let settings_path = self.volume_root.join("settings.toml");
        let mail_path = self.volume_root.join("mail.toml");
        if !settings_path.exists() && !mail_path.exists() {
            return Ok(None);
        }
        let mut problems = Vec::new();
        let settings = Settings::read(&settings_path).map_err(|e| e.to_string());
        let mail = Mail::read(&mail_path).map_err(|e| e.to_string());
        match (settings, mail) {
            (Ok(settings), Ok(mail)) => {
                if let Err(e) = settings.validate() {
                    problems.push(e.to_string());
                }
                if let Err(e) = mail.validate(&settings) {
                    problems.push(e.to_string());
                }
                if problems.is_empty() {
                    return Ok(Some(StateSet { settings, mail }));
                }
            }
            (settings, mail) => {
                problems.extend(settings.err());
                problems.extend(mail.err());
            }
        }
        Err(problems)
    }

    /// Finish an interrupted commit: move the staged state files that are
    /// still in the staging folder into place.
    fn finish_commit(&self, staging: &Path) -> Result<(), String> {
        for name in ["settings.toml", "mail.toml"] {
            let staged = staging.join("state").join(name);
            if staged.exists() {
                fs::rename(&staged, self.volume_root.join(name))
                    .map_err(|e| format!("cannot finish the commit of {name}: {e}"))?;
            }
        }
        Ok(())
    }

    /// The live generated files (`generated/` and `dns-output/`).
    fn live_set(&self) -> RenderedSet {
        let mut set = RenderedSet::new();
        let mut paths = walk_files(&self.volume_root.join("generated"));
        paths.extend(walk_files(&self.volume_root.join("dns-output")));
        paths.sort();
        for path in paths {
            let Ok(relative) = path.strip_prefix(&self.volume_root) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if let Ok(content) = fs::read_to_string(&path) {
                set.add(&relative, &content, "", false);
            }
        }
        set
    }

    /// The staging folders of dead applies and the temporary files of
    /// interrupted writes. Only run under the apply lock.
    fn remove_leftovers(&self) -> Vec<String> {
        let mut removed = Vec::new();
        let Ok(entries) = fs::read_dir(&self.volume_root) else {
            return removed;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let gone = if name.starts_with(STAGING_PREFIX) && path.is_dir() {
                fs::remove_dir_all(&path).is_ok()
            } else if name.ends_with(".tmp") && path.is_file() {
                fs::remove_file(&path).is_ok()
            } else {
                false
            };
            if gone {
                removed.push(name);
            }
        }
        removed.sort();
        removed
    }

    /// The key conditions: enabled domains of the state with no key, and
    /// key folders with no domain in the state.
    fn key_conditions(&self, state: &StateSet) -> (Vec<String>, Vec<String>) {
        let domains: BTreeSet<&str> = state
            .mail
            .domains
            .iter()
            .map(|d| d.domain.as_str())
            .collect();
        let missing = state
            .mail
            .domains
            .iter()
            .filter(|d| d.enabled)
            .filter(|d| !crate::apply::keys::key_present(&self.keys_dir, &d.domain))
            .map(|d| d.domain.clone())
            .collect();
        let mut orphaned: Vec<String> = fs::read_dir(&self.keys_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| !domains.contains(name.as_str()))
            .collect();
        orphaned.sort();
        (missing, orphaned)
    }

    /// Mail directories of mailboxes that are neither in the state nor
    /// pending deletion.
    async fn orphaned_mail<C: DockerControl>(
        &self,
        control: &mut C,
        state: &StateSet,
    ) -> Vec<String> {
        let Ok(output) = control
            .run_command(Service::Imap, KnownCommand::ListMailboxes, &[], None)
            .await
        else {
            return Vec::new();
        };
        if output.exit_code != 0 {
            return Vec::new();
        }
        let pending = read_pending(&self.volume_root);
        output
            .stdout
            .lines()
            .filter_map(|l| l.split_once(' '))
            .filter(|(d, l)| !crate::apply::delete::mailbox_in_state(state, d, l))
            .filter(|(d, l)| !pending.iter().any(|(pd, pl)| pd == d && pl == l))
            .map(|(d, l)| format!("{l}@{d}"))
            .collect()
    }
}

/// Compare the live files with the render of the state.
pub fn compare(live: &RenderedSet, rendered: &RenderedSet) -> Vec<FileDrift> {
    let mut drift = Vec::new();
    for file in &rendered.files {
        match live.files.iter().find(|f| f.path == file.path) {
            None => drift.push(FileDrift::Missing {
                path: file.path.clone(),
            }),
            Some(l) if l.content != file.content => drift.push(FileDrift::Changed {
                path: file.path.clone(),
                live_lines: l.content.lines().count(),
                rendered_lines: file.content.lines().count(),
            }),
            Some(_) => {}
        }
    }
    for file in &live.files {
        if !rendered.files.iter().any(|f| f.path == file.path) {
            drift.push(FileDrift::Extra {
                path: file.path.clone(),
            });
        }
    }
    drift
}

/// The plan of a repair: write the differing files, reload the mail
/// server when its tables differ, restart the signer when its files
/// differ; stale services get both.
fn repair_plan(drift: &[FileDrift], stale: bool) -> Plan {
    let mut steps: Vec<Step> = drift
        .iter()
        .map(|d| Step {
            name: format!("write:{}", d.path()),
            target: Target::FileStore(d.path().to_string()),
            action: Action::WriteGeneratedFiles,
            data: d.path().to_string(),
        })
        .collect();
    let touches = |prefix: &str| drift.iter().any(|d| d.path().starts_with(prefix));
    if stale || touches("generated/postfix") {
        steps.push(Step {
            name: "reload:mta".to_string(),
            target: Target::Container(Service::Mta),
            action: Action::Reload(Service::Mta),
            data: "mta".to_string(),
        });
    }
    if stale || touches("generated/dkim") {
        steps.push(Step {
            name: "restart:dkim".to_string(),
            target: Target::Container(Service::Dkim),
            action: Action::Restart(Service::Dkim),
            data: "dkim".to_string(),
        });
    }
    Plan { steps }
}

/// The pending-deletions list (ticket E4-08, part C).
fn read_pending(volume_root: &Path) -> Vec<(String, String)> {
    fs::read_to_string(crate::apply::delete::pending_file_path(volume_root))
        .unwrap_or_default()
        .lines()
        .filter_map(crate::apply::delete::parse_line)
        .collect()
}

/// The identifier of the state on disk, if it is valid (for the status
/// page and the tests).
pub fn current_state_id(volume_root: &Path) -> Option<String> {
    let settings = Settings::read(&volume_root.join("settings.toml")).ok()?;
    let mail = Mail::read(&volume_root.join("mail.toml")).ok()?;
    Some(state_id(&StateSet { settings, mail }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::exec::progress::Handle;
    use crate::apply::plan::testutil::{base_state, mailbox};
    use crate::docker::fake::FakeDockerControl;
    use crate::state::Domain;
    use std::path::PathBuf;

    /// A fresh data folder `<tmp>/reconcile-<name>` with the config
    /// volume (`config/`) holding `state` (state files and live files)
    /// and the keys volume (`dkim-keys/`) holding a key per listed domain.
    fn setup(name: &str, state: &StateSet, keyed: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("reconcile-{name}"));
        let _ = fs::remove_dir_all(&root);
        let config = root.join("config");
        fs::create_dir_all(&config).unwrap();
        for domain in keyed {
            let (key, record) = crate::apply::keys::key_paths(&root.join("dkim-keys"), domain);
            fs::create_dir_all(key.parent().unwrap()).unwrap();
            fs::write(&key, format!("key of {domain}")).unwrap();
            fs::write(&record, format!("record of {domain}")).unwrap();
        }
        write_state(&config, state);
        let keys = crate::apply::keys::signing_keys(state, &root.join("dkim-keys"));
        for file in render::render_set(&state.settings, &state.mail, &keys).files {
            let path = config.join(&file.path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &file.content).unwrap();
        }
        root
    }

    fn write_state(config: &Path, state: &StateSet) {
        state
            .settings
            .write_file(&config.join("settings.toml"))
            .unwrap();
        state
            .mail
            .write_file(&config.join("mail.toml"), &state.settings)
            .unwrap();
    }

    fn executor(root: &Path) -> Executor {
        Executor::new(root.join("config")).with_progress(Handle::default())
    }

    fn fake(root: &Path) -> FakeDockerControl {
        let mut control = FakeDockerControl::new();
        control.use_live_volume(&root.join("config"));
        control
    }

    fn with_domain(state: &StateSet, domain: &str) -> StateSet {
        let mut next = state.clone();
        next.mail.domains.push(Domain {
            domain: domain.to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("dora"), mailbox("ed")],
        });
        next
    }

    /// The key files of the given domains.
    fn keys(root: &Path, domains: &[&str]) -> Vec<Vec<u8>> {
        domains
            .iter()
            .flat_map(|d| {
                let (key, record) = crate::apply::keys::key_paths(&root.join("dkim-keys"), d);
                [fs::read(key).unwrap(), fs::read(record).unwrap()]
            })
            .collect()
    }

    /// The step boundaries an apply passed, from its journal record.
    fn boundaries(executor: &Executor) -> Vec<String> {
        let last = executor.journal.last_apply().unwrap().unwrap();
        let mut names = Vec::new();
        for record in last.records {
            if let Event::StepBegin(name) = record.event {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    /// The kill matrix (ticket E4-09, steps 9 and 10, hypothesis A5):
    /// for every step boundary of the apply from `old` to `new`, the
    /// apply is stopped there as if the process were killed; a new
    /// executor reconciles; the system must then be consistent with the
    /// old state (no commit) or the new one (commit), with the long-lived
    /// keys unchanged, no leftovers, and the deletions done.
    async fn kill_matrix(name: &str, old: StateSet, new: StateSet, keyed: &[&str]) -> usize {
        let long_lived: Vec<&str> = keyed
            .iter()
            .copied()
            .filter(|d| new.mail.domains.iter().any(|n| n.domain == *d))
            .filter(|d| old.mail.domains.iter().any(|o| o.domain == *d))
            .collect();
        let root = setup(&format!("{name}-clean"), &old, keyed);
        let clean = executor(&root);
        let result = clean
            .apply(&mut fake(&root), old.clone(), new.clone())
            .await;
        assert!(result.is_applied_and_verified(), "{name}: {result:?}");
        let steps = boundaries(&clean);
        assert!(steps.len() > 5, "{name}: {steps:?}");
        let (old_id, new_id) = (state_id(&old), state_id(&new));
        for step in &steps {
            let root = setup(
                &format!("{name}-{}", step.replace([':', '/'], "_")),
                &old,
                keyed,
            );
            let keys_before = keys(&root, &long_lived);
            let mut control = fake(&root);
            let mut killed = executor(&root);
            killed.failpoint = Some(step.clone());
            let result = killed.apply(&mut control, old.clone(), new.clone()).await;
            assert_eq!(
                result,
                ApplyResult::Interrupted { step: step.clone() },
                "{name}"
            );

            // The service starts again: the reconcile runs first.
            let restarted = executor(&root);
            let report = restarted.reconcile(&mut control).await;
            let on_disk = current_state_id(&root.join("config"));
            assert!(
                on_disk == Some(old_id.clone()) || on_disk == Some(new_id.clone()),
                "{name} killed at {step}: the state is neither the old nor the new one"
            );
            assert!(report.consistent(), "{name} killed at {step}: {report:?}");
            println!(
                "{name}	{step}	{}",
                if on_disk == Some(new_id.clone()) {
                    "new state (committed)"
                } else {
                    "old state (not committed)"
                }
            );
            let check = restarted.check_drift(&mut control).await;
            assert!(
                check.drift.is_empty() && check.stale_services.is_none(),
                "{name} killed at {step}: still drifting: {check:?}"
            );
            assert_eq!(
                keys(&root, &long_lived),
                keys_before,
                "{name} killed at {step}: a long-lived key changed"
            );
            let leftovers: Vec<String> = fs::read_dir(root.join("config"))
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with(STAGING_PREFIX) || n.ends_with(".tmp"))
                .collect();
            assert!(
                leftovers.is_empty(),
                "{name} killed at {step}: {leftovers:?}"
            );
            assert!(
                read_pending(&root.join("config")).is_empty(),
                "{name} killed at {step}: pending deletions left"
            );
            let last = restarted.journal.read().unwrap().records.pop().unwrap();
            assert!(
                matches!(last.event, Event::Reconciled(_)),
                "{name} killed at {step}: no reconcile record"
            );
        }
        steps.len()
    }

    #[tokio::test]
    async fn kill_matrix_add_domain_with_mailboxes() {
        let old = base_state();
        let new = with_domain(&old, "third.test");
        kill_matrix("add-domain", old, new, &["client.test", "third.test"]).await;
    }

    #[tokio::test]
    async fn kill_matrix_remove_mailbox() {
        let old = base_state();
        let mut new = old.clone();
        new.mail.domains[0]
            .mailboxes
            .retain(|m| m.local_part != "bob");
        kill_matrix("remove-mailbox", old, new, &["client.test"]).await;
    }

    #[tokio::test]
    async fn kill_matrix_change_password() {
        let old = base_state();
        let mut new = old.clone();
        new.mail.domains[0].mailboxes[0].password_hash = "hash-new".to_string();
        kill_matrix("change-password", old, new, &["client.test"]).await;
    }

    #[tokio::test]
    async fn kill_matrix_change_settings() {
        let old = base_state();
        let mut new = old.clone();
        new.settings.queue_lifetime_days = 50;
        new.settings.accept_any_recipient = true;
        kill_matrix("change-settings", old, new, &["client.test"]).await;
    }

    #[tokio::test]
    async fn kill_matrix_remove_domain() {
        let old = with_domain(&base_state(), "third.test");
        let new = base_state();
        kill_matrix("remove-domain", old, new, &["client.test", "third.test"]).await;
    }

    #[tokio::test]
    async fn a_consistent_system_needs_nothing() {
        let state = base_state();
        let root = setup("clean", &state, &["client.test"]);
        let report = executor(&root).reconcile(&mut fake(&root)).await;
        assert!(report.consistent(), "{report:?}");
        assert!(report.drift.is_empty());
        assert!(report.repair.is_none());
    }

    #[tokio::test]
    async fn first_run_is_reported_and_nothing_is_written() {
        let root = std::env::temp_dir().join("reconcile-first-run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("config")).unwrap();
        let report = executor(&root).reconcile(&mut fake(&root)).await;
        assert!(report.first_run);
        assert!(!root.join("config/settings.toml").exists());
        assert!(!root.join("config/generated").exists());
    }

    /// An invalid hand-edited state stops the reconcile with the list
    /// of problems and changes nothing; the services are not touched.
    #[tokio::test]
    async fn an_invalid_state_changes_nothing() {
        let state = base_state();
        let root = setup("invalid", &state, &["client.test"]);
        let config = root.join("config");
        fs::write(config.join("mail.toml"), "this is = not [a valid state").unwrap();
        fs::write(config.join("generated/postfix/transport"), "hand edit\n").unwrap();
        let files = |config: &Path| -> Vec<(PathBuf, Vec<u8>)> {
            walk_files(config)
                .into_iter()
                .filter(|p| !p.ends_with(crate::apply::journal::JOURNAL_FILE_NAME))
                .map(|p| (p.clone(), fs::read(&p).unwrap()))
                .collect()
        };
        let before = files(&config);
        let mut control = fake(&root);
        let report = executor(&root).reconcile(&mut control).await;
        assert!(!report.invalid_state.is_empty(), "{report:?}");
        assert!(report.repair.is_none());
        assert_eq!(files(&config), before, "the reconcile changed a file");
        assert!(!control
            .calls
            .iter()
            .any(|c| matches!(c.command, KnownCommand::Reload)));
    }

    /// The drift check is busy (the callers keep the last report) while
    /// the journal shows an apply in progress, and runs again once the
    /// apply has ended (ticket E5-06).
    #[tokio::test]
    async fn the_drift_check_is_busy_during_an_apply() {
        let state = base_state();
        let root = setup("drift-busy", &state, &["client.test"]);
        let mut control = fake(&root);
        let executor = executor(&root);
        executor
            .journal
            .record("busy-1", Event::StepBegin("reload:mta".to_string()))
            .unwrap();
        let check = executor.check_drift(&mut control).await;
        assert!(check.busy(), "{check:?}");
        assert!(check.drift.is_empty());
        executor
            .journal
            .record("busy-1", Event::End("Applied and verified".to_string()))
            .unwrap();
        let check = executor.check_drift(&mut control).await;
        assert!(!check.busy(), "{check:?}");
    }

    /// Drift (ticket E4-09, part C): a changed, a missing and an extra
    /// generated file are each named, with no content; the check writes
    /// nothing; the reconcile repairs them.
    #[tokio::test]
    async fn drift_is_detected_named_and_repaired() {
        let state = base_state();
        let root = setup("drift", &state, &["client.test"]);
        let config = root.join("config");
        fs::write(
            config.join("generated/postfix/recipient_bcc"),
            "secret-looking content\n",
        )
        .unwrap();
        fs::remove_file(config.join("generated/postfix/transport")).unwrap();
        fs::write(config.join("generated/postfix/extra_table"), "x\n").unwrap();
        let mut control = fake(&root);
        let check = executor(&root).check_drift(&mut control).await;
        let paths: Vec<&str> = check.drift.iter().map(FileDrift::path).collect();
        assert!(
            paths.contains(&"generated/postfix/recipient_bcc"),
            "{paths:?}"
        );
        assert!(paths.contains(&"generated/postfix/transport"), "{paths:?}");
        assert!(
            paths.contains(&"generated/postfix/extra_table"),
            "{paths:?}"
        );
        let shown: String = check.drift.iter().map(|d| d.to_string()).collect();
        assert!(!shown.contains("secret-looking"));
        // The check wrote nothing.
        assert!(!config.join("generated/postfix/transport").exists());

        let report = executor(&root).reconcile(&mut control).await;
        assert!(report.consistent(), "{report:?}");
        assert!(executor(&root)
            .check_drift(&mut control)
            .await
            .drift
            .is_empty());
        assert!(!config.join("generated/postfix/extra_table").exists());
    }

    /// A service running with stale configuration (the files match, the
    /// signer did not load them) is drift too, and repaired.
    #[tokio::test]
    async fn stale_services_are_drift() {
        let state = base_state();
        let root = setup("stale", &state, &["client.test"]);
        let mut control = fake(&root);
        control.live.as_mut().unwrap().dkim_domains.clear();
        let check = executor(&root).check_drift(&mut control).await;
        assert!(check.drift.is_empty());
        assert!(check.stale_services.is_some(), "{check:?}");
        let report = executor(&root).reconcile(&mut control).await;
        assert!(report.consistent(), "{report:?}");
        assert!(executor(&root)
            .check_drift(&mut control)
            .await
            .stale_services
            .is_none());
    }

    /// A missing key, an orphaned key and orphaned mail data are reported
    /// and never acted on.
    #[tokio::test]
    async fn key_and_mail_conditions_are_reported_not_acted_on() {
        let state = with_domain(&base_state(), "third.test");
        let root = setup("conditions", &state, &["client.test", "gone.test"]);
        let mut control = fake(&root);
        control.push_script_match(
            crate::docker::fake::ScriptMatch::ListMailboxes,
            crate::docker::fake::ScriptedOutcome::Ok {
                exit_code: 0,
                stdout: "client.test alice\nold.test zoe\n".to_string(),
                stderr: String::new(),
            },
        );
        let report = executor(&root).reconcile(&mut control).await;
        assert_eq!(report.key_missing, vec!["third.test".to_string()]);
        assert_eq!(report.orphaned_keys, vec!["gone.test".to_string()]);
        assert_eq!(report.orphaned_mail, vec!["zoe@old.test".to_string()]);
        assert!(root.join("dkim-keys/gone.test").exists());
        assert!(!root.join("dkim-keys/third.test").exists());
        assert!(!control.calls.iter().any(|c| matches!(
            c.command,
            KnownCommand::RunKeyGenerator { .. } | KnownCommand::DeleteMailbox { .. }
        )));
    }

    /// The empty and damaged cases (ticket E4-09, step 13): a state with
    /// zero domains, an empty journal, a garbage journal line, a staging
    /// folder and a temporary file left by a crash.
    #[tokio::test]
    async fn empty_and_damaged_cases_reconcile() {
        let mut empty = base_state();
        empty.mail.domains.clear();
        let root = setup("empty", &empty, &[]);
        let config = root.join("config");
        fs::write(config.join(crate::apply::journal::JOURNAL_FILE_NAME), "").unwrap();
        let report = executor(&root).reconcile(&mut fake(&root)).await;
        assert!(report.consistent(), "{report:?}");

        fs::write(
            config.join(crate::apply::journal::JOURNAL_FILE_NAME),
            "garbage line\n\u{1}\u{2}",
        )
        .unwrap();
        fs::create_dir_all(config.join("apply-123-0/generated")).unwrap();
        fs::write(config.join("mail.toml.tmp"), "half").unwrap();
        let report = executor(&root).reconcile(&mut fake(&root)).await;
        assert!(report.consistent(), "{report:?}");
        assert_eq!(
            report.leftovers_removed,
            vec!["apply-123-0".to_string(), "mail.toml.tmp".to_string()]
        );
    }

    /// A stop request (SIGTERM) ends the apply at the next step
    /// boundary, and the reconcile at the next start makes the system
    /// consistent (ticket E4-09, step 12, option b).
    #[tokio::test]
    async fn a_stop_request_ends_at_a_boundary_and_reconcile_completes() {
        let old = base_state();
        let mut new = old.clone();
        new.mail.domains[0].mailboxes.push(mailbox("carol"));
        let root = setup("sigterm", &old, &["client.test"]);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let stopping = executor(&root).with_stop(stop);
        let mut control = fake(&root);
        let result = stopping.apply(&mut control, old.clone(), new).await;
        assert!(
            matches!(result, ApplyResult::Interrupted { .. }),
            "{result:?}"
        );
        let report = executor(&root).reconcile(&mut control).await;
        assert!(report.consistent(), "{report:?}");
        assert_eq!(current_state_id(&root.join("config")), Some(state_id(&old)));
    }
}
