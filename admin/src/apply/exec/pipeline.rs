#![allow(dead_code)]

use crate::apply::exec::lock;
use crate::apply::exec::result::ApplyResult;
use crate::apply::journal::{self, Event, Journal};
use crate::apply::plan::build_plan;
use crate::apply::plan::compute_change_set;
use crate::apply::plan::steps::{Action, Plan};
use crate::apply::plan::StateSet;
use crate::apply::verify::Login;
use crate::docker::error::ControlError;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use crate::render;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// The total time limit of an apply (ticket E4-07, step
/// 10): the total time of an apply has a limit; the value
/// is tied to the scale target of the epic.
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);

/// The time limit of one service restart, until the service
/// is healthy again (the signer restart-to-healthy is ~5 s,
/// E2-08, plus the health check interval).
pub const RESTART_TIMEOUT: Duration = Duration::from_secs(45);

/// The prefix of a staging folder in the config volume
/// (`apply-<id>`); a folder left by a dead apply is removed
/// by the reconcile.
pub const STAGING_PREFIX: &str = "apply-";

/// A deliberate break for the whole-stack and pipeline tests (ticket
/// E4-08, step 4): the apply leaves the live system out of line with
/// the state it claims, and the verification must catch it.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Break {
    /// Skip the mail server reload: it keeps the old tables.
    SkipMtaReload,
    /// After the swap, give a key of a live table another value.
    WrongTableValue {
        file: String,
        key: String,
        value: String,
    },
    /// After the swap, drop a user's line from the live user file.
    DropUser { user: String },
    /// Skip the signer restart: it keeps the old domain list.
    SkipSignerRestart,
    /// After the swap, break the signer's configuration: it cannot
    /// start.
    BrokenSignerConfig,
}

/// The apply executor: it runs the pipeline (stage, snapshot,
/// swap, reloads, verify, commit) against a "config volume"
/// (a directory that plays the role of the shared volume).
pub struct Executor {
    pub volume_root: PathBuf,
    /// The keys volume (ticket E4-08, part B): by default the
    /// `dkim-keys` folder next to the config volume; the
    /// service passes its configured keys folder
    /// (`CONTINGENCY_KEYS_DIR`) through `with_keys_dir`.
    pub keys_dir: PathBuf,
    /// The total time limit of an apply.
    pub total_timeout: Duration,
    /// The progress this executor publishes (the global one
    /// by default, see `with_progress`).
    pub progress: crate::apply::exec::progress::Handle,
    /// The journal of the config volume (ticket E4-09, part A).
    pub journal: Journal,
    /// Set when the service is asked to stop (SIGTERM): the apply
    /// stops at its next step boundary and leaves the journal for
    /// the reconcile at the next start (ticket E4-09, step 12).
    pub stop: Arc<AtomicBool>,
    /// The deliberate breaks of a test.
    #[cfg(test)]
    pub breaks: Vec<Break>,
    /// The step boundary at which a test makes the apply stop as if
    /// the process were killed (ticket E4-09, part D).
    #[cfg(test)]
    pub failpoint: Option<String>,
}

/// The stop flag of the process: set when the service is asked to stop
/// (SIGTERM); every executor stops its apply at the next step boundary.
pub fn stop_flag() -> Arc<AtomicBool> {
    static STOP: std::sync::OnceLock<Arc<AtomicBool>> = std::sync::OnceLock::new();
    STOP.get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

/// What an apply or a reconcile makes live (ticket E4-09: a normal
/// apply and the repair share one code path for staging, swapping,
/// reloading and verifying).
pub(crate) struct Job<'a> {
    /// The identifier of the run (journal, staging folder).
    pub id: String,
    /// The generated files that are live now.
    pub old_set: render::RenderedSet,
    /// The generated files to make live.
    pub new_set: render::RenderedSet,
    /// The plan: its reload, restart and delete-key steps run.
    pub plan: Plan,
    /// The state the job makes current: committed by an apply, already
    /// committed for a reconcile. The deletions never touch a mailbox
    /// present in it.
    pub state: &'a StateSet,
    /// Whether to write `state` as the new state file (an apply).
    pub commit: bool,
    /// The mailbox data to delete after the commit.
    pub pending: Vec<(String, String)>,
    /// The keys this run created (removed if it rolls back).
    pub created_keys: Vec<String>,
    /// The passwords set by the request (tested by login).
    pub logins: &'a [Login],
    /// Whether a failure rolls back (an apply) or is reported and
    /// marks the system inconsistent (a reconcile: never back to a
    /// half state).
    pub roll_back: bool,
}

impl Executor {
    pub fn new(volume_root: PathBuf) -> Self {
        let keys_dir = crate::apply::keys::keys_dir_for(&volume_root);
        let journal = Journal::new(&volume_root);
        Self {
            volume_root,
            keys_dir,
            total_timeout: TOTAL_TIMEOUT,
            progress: crate::apply::exec::progress::global(),
            journal,
            stop: stop_flag(),
            #[cfg(test)]
            breaks: Vec::new(),
            #[cfg(test)]
            failpoint: None,
        }
    }

    /// Use the given keys folder instead of the default one.
    pub fn with_keys_dir(mut self, keys_dir: PathBuf) -> Self {
        self.keys_dir = keys_dir;
        self
    }

    /// Publish the progress into the given structure instead
    /// of the global one.
    pub fn with_progress(mut self, progress: crate::apply::exec::progress::Handle) -> Self {
        self.progress = progress;
        self
    }

    /// Stop at the next step boundary once the flag is set.
    pub fn with_stop(mut self, stop: Arc<AtomicBool>) -> Self {
        self.stop = stop;
        self
    }

    /// A new run identifier: unique across restarts (the time and a
    /// counter), so a staging folder of a dead process is never reused.
    pub(crate) fn new_id() -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{secs}-{}", NEXT_ID.fetch_add(1, Ordering::SeqCst))
    }

    /// Run the pipeline for the change from `old` to `new`, with no
    /// plaintext password (a re-apply, a hand edit, a removal).
    pub async fn apply<C: DockerControl>(
        &self,
        control: &mut C,
        old: StateSet,
        new: StateSet,
    ) -> ApplyResult {
        self.apply_with_logins(control, old, new, &[]).await
    }

    /// Run the pipeline for the change from `old` to `new`; `logins`
    /// are the passwords this request set, which the verification
    /// tests by login (ticket E4-08, part A).
    pub async fn apply_with_logins<C: DockerControl>(
        &self,
        control: &mut C,
        old: StateSet,
        new: StateSet,
        logins: &[Login],
    ) -> ApplyResult {
        // 1. The change set (ticket E4-06) and no-op detection.
        let change_set = match compute_change_set(&old, &new) {
            Ok(change_set) => change_set,
            Err(e) => {
                return ApplyResult::Refused {
                    reason: format!("invalid states: {e:?}"),
                }
            }
        };
        if change_set.changes.is_empty() {
            return ApplyResult::NothingToDo;
        }
        // 2. The global lock (ticket E4-07, step 2).
        let lock = match lock::acquire(lock::LOCK_TIMEOUT).await {
            Some(lock) => lock,
            None => {
                return ApplyResult::Refused {
                    reason: "another apply is running".to_string(),
                }
            }
        };
        let id = Self::new_id();
        let result = match tokio::time::timeout(
            self.total_timeout,
            self.run_locked(control, &id, old, new, &change_set, logins),
        )
        .await
        {
            Ok(result) => result,
            // After its commit the change is made: a timeout then leaves
            // only the deletions, which the next re-apply finishes.
            Err(_) if self.committed(&id) => ApplyResult::AppliedWithWarnings {
                coverage: Default::default(),
                warnings: vec![
                    "the apply took too long after its commit; Re-apply finishes the \
                     remaining deletions"
                        .to_string(),
                ],
            },
            Err(_) => ApplyResult::Refused {
                reason: "the apply timed out (the total time limit was exceeded)".to_string(),
            },
        };
        // The result closes the apply's journal record; an interrupted
        // apply leaves its record open for the reconcile.
        if !matches!(result, ApplyResult::Interrupted { .. }) {
            let _ = self.journal.record(&id, Event::End(result.to_string()));
        }
        drop(lock);
        result
    }

    async fn run_locked<C: DockerControl>(
        &self,
        control: &mut C,
        id: &str,
        old: StateSet,
        new: StateSet,
        change_set: &crate::apply::plan::change::ChangeSet,
        logins: &[Login],
    ) -> ApplyResult {
        // 0. Resource checks before starting (ticket
        //    E4-07, step 13): every required service must
        //    be running.
        if let Err(reason) = self.check_resources(control).await {
            return ApplyResult::Refused { reason };
        }
        // The plan (ticket E4-06) and the progress.
        let plan = build_plan(change_set);
        self.progress.lock().await.begin();
        for step in &plan.steps {
            self.progress.lock().await.set_current(&step.name);
        }
        // The journal record of this apply begins (write-ahead):
        // the state it starts from, the state it aims at, the plan.
        let summary = crate::apply::plan::summarize(&plan, change_set).human;
        let _ = self.journal.rotate();
        if let Err(e) = self.journal.record(
            id,
            Event::Begin {
                old_state: state_id(&old),
                new_state: state_id(&new),
                summary,
            },
        ) {
            return ApplyResult::Refused {
                reason: format!("cannot write the journal: {e}"),
            };
        }

        // The keys volume of this apply (ticket E4-08, part B).
        let keys_dir = &self.keys_dir;
        let old_keys = crate::apply::keys::signing_keys(&old, keys_dir);
        let old_set = render::render_set(&old.settings, &old.mail, &old_keys);

        // The create-key steps (ticket E4-08, part B): the key of a
        // domain added by this change, only when its folder is absent
        // (idempotence). The keys are created before the render,
        // because the signer tables list them; nothing live has
        // changed yet, so a failure only removes the keys this run
        // created.
        let mut created_keys: Vec<String> = Vec::new();
        for step in &plan.steps {
            if let Action::CreateKey = step.action {
                let domain = step.data.clone();
                if crate::apply::keys::key_present(keys_dir, &domain) {
                    continue;
                }
                if let Some(stopped) = self.boundary(id, &step.name) {
                    for k in &created_keys {
                        let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
                    }
                    return stopped;
                }
                match crate::apply::keys::create_key(control, keys_dir, &domain).await {
                    Ok(()) => created_keys.push(domain),
                    Err(e) => {
                        for k in &created_keys {
                            let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
                        }
                        self.progress
                            .lock()
                            .await
                            .fail(&format!("create-key:{domain}"), &e);
                        return ApplyResult::FailedAndRolledBack {
                            failing_step: format!("create-key:{domain}"),
                            error: e,
                        };
                    }
                }
                self.end(id, &step.name);
            }
        }

        // The new set: the new state with the keys of the keys
        // volume (including the ones just created).
        let new_keys = crate::apply::keys::signing_keys(&new, keys_dir);
        let new_set = render::render_set(&new.settings, &new.mail, &new_keys);
        let pending: Vec<(String, String)> = plan
            .steps
            .iter()
            .filter(|s| matches!(s.action, Action::DeleteMailboxData))
            .filter_map(|s| crate::apply::delete::parse_line(&s.data))
            .collect();
        let job = Job {
            id: id.to_string(),
            old_set,
            new_set,
            plan,
            state: &new,
            commit: true,
            pending,
            created_keys,
            logins,
            roll_back: true,
        };
        self.execute(control, job).await
    }

    /// Run a job: stage, pre-check, snapshot, swap, reload, verify,
    /// commit (an apply), delete. Shared by the apply and the
    /// reconcile (ticket E4-09).
    pub(crate) async fn execute<C: DockerControl>(
        &self,
        control: &mut C,
        job: Job<'_>,
    ) -> ApplyResult {
        let id = job.id.as_str();
        let keys_dir = &self.keys_dir;

        // Resource check (ticket E4-07, step 13): the staging and the
        // previous snapshot need disk space in the config volume.
        let required: u64 = job
            .new_set
            .files
            .iter()
            .chain(&job.old_set.files)
            .map(|f| f.content.len() as u64)
            .sum();
        if let Err(reason) = check_disk_space(&self.volume_root, required) {
            for k in &job.created_keys {
                let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
            }
            return ApplyResult::Refused { reason };
        }

        // 3. Stage the new generated set, and the new state files of
        //    an apply, in the staging folder of this run.
        if let Some(stopped) = self.boundary(id, "stage") {
            return stopped;
        }
        let staging_rel = format!("{STAGING_PREFIX}{id}");
        let staging_dir = self.volume_root.join(&staging_rel);
        // A failure before the swap changed nothing live: remove what
        // this run wrote (the staging folder, the keys it created).
        let before_change = |failing_step: String, error: String| {
            let _ = fs::remove_dir_all(&staging_dir);
            for k in &job.created_keys {
                let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
            }
            ApplyResult::FailedBeforeChange {
                failing_step,
                error,
            }
        };
        for file in &job.new_set.files {
            if let Err(e) = write_file(&staging_dir, &file.path, &file.content, file.mode) {
                return before_change(format!("stage:{}", file.path), format!("{e:?}"));
            }
        }
        if job.commit {
            if let Err(e) = stage_state(&staging_dir, job.state) {
                return before_change("stage:state".to_string(), e);
            }
        }
        self.end(id, "stage");

        // 4. Pre-check: the staged tables are readable by the mail
        //    server's own lookup tool, and the users of the live set
        //    exist. A failure stops before anything live changed.
        if let Some(stopped) = self.boundary(id, "precheck") {
            return stopped;
        }
        if let Err(reason) = precheck(control, &job.new_set, &job.old_set, &staging_rel).await {
            let _ = fs::remove_dir_all(&staging_dir);
            for k in &job.created_keys {
                let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
            }
            return ApplyResult::FailedBeforeChange {
                failing_step: "precheck".to_string(),
                error: reason,
            };
        }
        self.end(id, "precheck");

        // 5. Snapshot the live files into the previous folder,
        //    before any swap.
        if let Some(stopped) = self.boundary(id, "snapshot") {
            return stopped;
        }
        let previous_dir = self.volume_root.join("previous");
        let _ = fs::remove_dir_all(&previous_dir);
        for file in &job.old_set.files {
            let src = self.volume_root.join(&file.path);
            if !src.exists() {
                // A reconcile may find a file missing (drift): there
                // is nothing to snapshot for it.
                if job.roll_back {
                    return ApplyResult::FailedAndRollbackFailed {
                        failing_step: format!("snapshot:{}", file.path),
                        error: "live file missing".to_string(),
                    };
                }
                continue;
            }
            let dst = previous_dir.join(&file.path);
            let copied = copy_file(&src, &dst).and_then(|()| {
                if fs::read(&src)? == fs::read(&dst)? {
                    Ok(())
                } else {
                    Err(std::io::Error::other("snapshot copy differs"))
                }
            });
            if let Err(e) = copied {
                return before_change(format!("snapshot:{}", file.path), format!("{e:?}"));
            }
        }
        self.end(id, "snapshot");

        // 5. Swap: move each staged file into its live place with an
        //    atomic rename, then remove the files the new set does
        //    not have.
        for file in &job.new_set.files {
            let step = format!("swap:{}", file.path);
            if let Some(stopped) = self.boundary(id, &step) {
                return stopped;
            }
            let src = staging_dir.join(&file.path);
            let dst = self.volume_root.join(&file.path);
            let moved = match dst.parent() {
                Some(parent) => fs::create_dir_all(parent).and_then(|()| fs::rename(&src, &dst)),
                None => fs::rename(&src, &dst),
            };
            if let Err(e) = moved {
                return self.fail(control, &job, step, format!("{e:?}")).await;
            }
        }
        for file in &job.old_set.files {
            if !job.new_set.files.iter().any(|n| n.path == file.path) {
                let dst = self.volume_root.join(&file.path);
                if dst.exists() {
                    if let Err(e) = fs::remove_file(&dst) {
                        let step = format!("remove:{}", file.path);
                        return self.fail(control, &job, step, format!("{e:?}")).await;
                    }
                }
            }
        }
        self.end(id, "swap");
        for step in &job.plan.steps {
            if matches!(step.action, Action::WriteGeneratedFiles) {
                self.progress.lock().await.complete(&step.name);
            }
        }
        #[cfg(test)]
        self.apply_file_breaks();

        // The reload lines of the mail server's log before the reloads, in a
        // fixed window: at the verify step the same window must hold more.
        let reload_since = journal::unix_now() as i64 - crate::apply::verify::RELOAD_WINDOW;
        let reloads_before = crate::apply::verify::count_mta_reloads(control, reload_since)
            .await
            .unwrap_or(usize::MAX);
        // 6. Reload, then restart, the services in plan order.
        for step in &job.plan.steps {
            let Action::Reload(service) = step.action else {
                continue;
            };
            #[cfg(test)]
            if self.breaks.contains(&Break::SkipMtaReload) {
                continue;
            }
            // KnownCommand::Reload is the postfix reload (mta); the
            // mailbox server reads its user file at each lookup.
            if service != Service::Mta {
                continue;
            }
            if let Some(stopped) = self.boundary(id, &step.name) {
                return stopped;
            }
            if let Err(e) = reload_mta(control).await {
                return self
                    .fail(control, &job, step.name.clone(), format!("{e:?}"))
                    .await;
            }
            self.end(id, &step.name);
        }
        for step in &job.plan.steps {
            let Action::Restart(service) = step.action else {
                continue;
            };
            #[cfg(test)]
            if self.breaks.contains(&Break::SkipSignerRestart) {
                continue;
            }
            if let Some(stopped) = self.boundary(id, &step.name) {
                return stopped;
            }
            if let Err(e) = control.restart(service, true, RESTART_TIMEOUT).await {
                return self
                    .fail(control, &job, step.name.clone(), format!("{e:?}"))
                    .await;
            }
            self.end(id, &step.name);
        }
        for step in &job.plan.steps {
            if matches!(step.action, Action::Reload(_) | Action::Restart(_)) {
                self.progress.lock().await.complete(&step.name);
            }
        }

        // 6.5 Verification (ticket E4-08, part A).
        if let Some(stopped) = self.boundary(id, "verify") {
            return stopped;
        }
        let mta_reloaded = job
            .plan
            .steps
            .iter()
            .any(|s| matches!(s.action, Action::Reload(Service::Mta)));
        if mta_reloaded {
            if let Err(reason) =
                crate::apply::verify::verify_mta_reloaded(control, reload_since, reloads_before)
                    .await
            {
                return self.fail(control, &job, "verify".to_string(), reason).await;
            }
        }
        let coverage =
            match crate::apply::verify::verify(control, &job.old_set, &job.new_set, job.logins)
                .await
            {
                Ok(coverage) => coverage,
                Err(reason) => return self.fail(control, &job, "verify".to_string(), reason).await,
            };
        self.end(id, "verify");

        // 7. The pending deletions, then the commit (an apply only).
        if job.commit {
            if let Some(stopped) = self.boundary(id, "pending") {
                return stopped;
            }
            if let Err(e) = crate::apply::delete::write_pending(&self.volume_root, &job.pending) {
                return self
                    .fail(
                        control,
                        &job,
                        "pending-deletions".to_string(),
                        format!("{e:?}"),
                    )
                    .await;
            }
            let _ = self.journal.record(id, Event::Pending(job.pending.len()));
            self.end(id, "pending");

            let new_id = state_id(job.state);
            if let Some(stopped) = self.boundary(id, "commit") {
                return stopped;
            }
            if let Err(e) = self.journal.record(id, Event::CommitBegin(new_id.clone())) {
                return self
                    .fail(control, &job, "commit".to_string(), format!("{e}"))
                    .await;
            }
            match self.commit_staged_state(id, &staging_dir) {
                Ok(None) => {}
                Ok(Some(stopped)) => return stopped,
                Err(e) => return self.fail(control, &job, "commit".to_string(), e).await,
            }
            let _ = self.journal.record(id, Event::Commit(new_id));
            self.progress.lock().await.complete("commit");
        }

        // 8. Cleanup: the staging folder.
        let _ = fs::remove_dir_all(&staging_dir);

        // Mail-data deletion (ticket E4-08, part C): after the
        // commit, the listed mailbox data.
        if let Some(stopped) = self.boundary(id, "deletions") {
            return stopped;
        }
        let outcome = crate::apply::delete::delete_pending(
            control,
            &self.volume_root,
            job.state,
            &job.pending,
        )
        .await;
        let mut warnings: Vec<String> = outcome.warnings;
        self.end(id, "deletions");
        // Key deletion (ticket E4-08, part B): last, after the commit.
        for step in &job.plan.steps {
            if let Action::DeleteKey = step.action {
                let domain = &step.data;
                if let Some(stopped) = self.boundary(id, &step.name) {
                    return stopped;
                }
                if let Err(e) = crate::apply::keys::delete_key_folder(keys_dir, domain) {
                    warnings.push(format!("delete key folder {domain}: {e}"));
                }
                self.end(id, &step.name);
            }
        }
        if !warnings.is_empty() {
            return ApplyResult::AppliedWithWarnings { coverage, warnings };
        }
        ApplyResult::AppliedAndVerified { coverage }
    }

    /// Whether the run `id` reached its commit (from the journal).
    fn committed(&self, id: &str) -> bool {
        self.journal
            .applies()
            .ok()
            .and_then(|a| a.into_iter().find(|a| a.id == id))
            .is_some_and(|a| a.committed())
    }

    /// A step boundary: the step is recorded in the journal before it
    /// runs (write-ahead), then the run stops here if the service is
    /// stopping or a test armed this failpoint. A stopped run does no
    /// cleanup and no rollback, like a killed process: the reconcile
    /// at the next start finishes or undoes it.
    pub(crate) fn boundary(&self, id: &str, step: &str) -> Option<ApplyResult> {
        if let Err(e) = self.journal.record(id, Event::StepBegin(step.to_string())) {
            return Some(ApplyResult::Refused {
                reason: format!("cannot write the journal: {e}"),
            });
        }
        // The failpoints build exits at once at the armed boundary,
        // as if killed (ticket E4-09, step 9). Production builds do
        // not contain this code.
        #[cfg(feature = "failpoints")]
        if std::env::var("CONTINGENCY_FAILPOINT").as_deref() == Ok(step) {
            std::process::exit(137);
        }
        #[cfg(test)]
        if self.failpoint.as_deref() == Some(step) {
            return Some(ApplyResult::Interrupted {
                step: step.to_string(),
            });
        }
        if self.stop.load(Ordering::SeqCst) {
            return Some(ApplyResult::Interrupted {
                step: step.to_string(),
            });
        }
        None
    }

    /// The end of a step, in the journal.
    pub(crate) fn end(&self, id: &str, step: &str) {
        let _ = self.journal.record(id, Event::StepEnd(step.to_string()));
    }

    /// A failed step: an apply rolls back; a reconcile reports the
    /// failure and marks the system inconsistent.
    async fn fail<C: DockerControl>(
        &self,
        control: &mut C,
        job: &Job<'_>,
        failing_step: String,
        error: String,
    ) -> ApplyResult {
        if !job.roll_back {
            let mut progress = self.progress.lock().await;
            progress.fail(&failing_step, &error);
            progress.set_inconsistent(true);
            return ApplyResult::FailedAndRollbackFailed {
                failing_step,
                error,
            };
        }
        self.rollback_after_swap(
            control,
            &job.old_set,
            &job.new_set,
            &job.plan,
            failing_step,
            error,
            &job.created_keys,
        )
        .await
    }

    /// The commit (ticket E4-09): move the staged state files into
    /// place. The journal holds "commit-begin" before the first
    /// rename, so a crash between the two renames is finished by the
    /// reconcile from the staged files (roll forward), never left as a
    /// mix of the old and the new state.
    pub(crate) fn commit_staged_state(
        &self,
        id: &str,
        staging_dir: &Path,
    ) -> Result<Option<ApplyResult>, String> {
        for name in ["settings.toml", "mail.toml"] {
            let staged = staging_dir.join("state").join(name);
            if !staged.exists() {
                continue;
            }
            let live = self.volume_root.join(name);
            if let Some(stopped) = self.boundary(id, &format!("commit:{name}")) {
                return Ok(Some(stopped));
            }
            if let Ok(previous) = fs::read(&live) {
                let backup = self.volume_root.join(format!("{name}.bak"));
                fs::write(&backup, previous).map_err(|e| format!("backup of {name}: {e}"))?;
            }
            fs::rename(&staged, &live).map_err(|e| format!("commit of {name}: {e}"))?;
        }
        Ok(None)
    }

    /// Roll back after the swap began: restore the snapshot files,
    /// remove the files that the old set does not have, reload and
    /// restart the services in the reverse order of the plan, and
    /// verify the old set again.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn rollback_after_swap<C: DockerControl>(
        &self,
        control: &mut C,
        old_set: &render::RenderedSet,
        from_set: &render::RenderedSet,
        plan: &Plan,
        failing_step: String,
        error: String,
        created_keys: &[String],
    ) -> ApplyResult {
        // Remove the keys this run created (a key created for an apply
        // that rolls back must be removed).
        let keys_dir = &self.keys_dir;
        for domain in created_keys {
            let _ = crate::apply::keys::delete_key_folder(keys_dir, domain);
        }
        // The pending deletions never happened (the commit did not
        // happen): remove the file.
        let _ = fs::remove_file(
            self.volume_root
                .join(crate::apply::delete::PENDING_FILE_NAME),
        );
        let previous_dir = self.volume_root.join("previous");
        // Restore the snapshot files (best effort: every step runs
        // even if some fail).
        let mut rollback_failures: Vec<(String, String)> = Vec::new();
        for file in &old_set.files {
            let src = previous_dir.join(&file.path);
            let dst = self.volume_root.join(&file.path);
            let restored = fs::read(&src).and_then(|content| {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&dst, content)
            });
            if let Err(e) = restored {
                rollback_failures.push((format!("restore:{}", file.path), format!("{e:?}")));
            }
        }
        // Remove the rendered files that the old set does not have.
        // Only the render's own folders (`generated/` and
        // `dns-output/`) are walked: the rest of the config volume
        // (the state files, the journal, the pending-deletions list,
        // the previous snapshot) is not the render's to remove.
        let mut all_files = walk_files(&self.volume_root.join("generated"));
        all_files.extend(walk_files(&self.volume_root.join("dns-output")));
        all_files.sort();
        all_files.dedup();
        for path in all_files {
            let relative = match path.strip_prefix(&self.volume_root) {
                Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            if !old_set.files.iter().any(|f| f.path == relative) {
                if let Err(e) = fs::remove_file(&path) {
                    rollback_failures.push((format!("remove:{}", relative), format!("{e:?}")));
                }
            }
        }
        // Reload and restart the services in the reverse order of the
        // plan (best effort).
        for step in plan.steps.iter().rev() {
            if let Action::Reload(Service::Mta) = step.action {
                if let Err(e) = reload_mta(control).await {
                    rollback_failures.push((step.name.clone(), format!("{e:?}")));
                }
            }
            if let Action::Restart(service) = step.action {
                if let Err(e) = control.restart(service, true, RESTART_TIMEOUT).await {
                    rollback_failures.push((step.name.clone(), format!("{e:?}")));
                }
            }
        }
        // A rollback is complete only when the previous state verifies
        // again (ticket E4-08, step 5): the change it undid is the
        // "old" side, so its entries must be gone.
        if rollback_failures.is_empty() {
            if let Err(reason) = crate::apply::verify::verify(control, from_set, old_set, &[]).await
            {
                rollback_failures.push(("verify-rollback".to_string(), reason));
            }
        }
        self.progress.lock().await.fail(&failing_step, &error);
        if !rollback_failures.is_empty() {
            // The rollback itself failed: set the persistent
            // inconsistent marker and report the "rollback failed"
            // result.
            let (step, error) = &rollback_failures[0];
            self.progress.lock().await.set_inconsistent(true);
            return ApplyResult::FailedAndRollbackFailed {
                failing_step: step.clone(),
                error: error.clone(),
            };
        }
        ApplyResult::FailedAndRolledBack {
            failing_step,
            error,
        }
    }
}

impl Executor {
    /// Apply the breaks that change live files after the swap.
    #[cfg(test)]
    fn apply_file_breaks(&self) {
        let edit = |path: &str, change: &dyn Fn(&str) -> String| {
            let path = self.volume_root.join(path);
            let content = fs::read_to_string(&path).unwrap_or_default();
            fs::write(&path, change(&content)).expect("break: write the live file");
        };
        // Rewrite each line of a file (None drops the line).
        let map_lines = |content: &str, f: &dyn Fn(&str) -> Option<String>| {
            let mut out = String::new();
            for line in content.lines() {
                if let Some(line) = f(line) {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            out
        };
        for b in &self.breaks {
            match b {
                Break::WrongTableValue { file, key, value } => edit(file, &|content| {
                    map_lines(content, &|l| match l.split_once(' ') {
                        Some((k, _)) if k == key => Some(format!("{k} {value}")),
                        _ => Some(l.to_string()),
                    })
                }),
                Break::DropUser { user } => edit("generated/dovecot/users", &|content| {
                    map_lines(content, &|l| {
                        (!l.starts_with(&format!("{user}:"))).then(|| l.to_string())
                    })
                }),
                Break::BrokenSignerConfig => edit("generated/dkim/dkimpy-milter.conf", &|_| {
                    "Mode s\nKeyTable /nonexistent/keytable\nSocket nonsense\n".to_string()
                }),
                Break::SkipMtaReload | Break::SkipSignerRestart => {}
            }
        }
    }
}

impl Executor {
    /// The resource checks before starting: every required
    /// service (mta, imap, dkim) must be running (the Docker
    /// socket answering is implied by the control layer
    /// calls succeeding).
    pub(crate) async fn check_resources<C: DockerControl>(
        &self,
        control: &mut C,
    ) -> Result<(), String> {
        for service in [Service::Mta, Service::Imap, Service::Dkim] {
            match control.inspect(service).await {
                Ok(info) if info.running => {}
                Ok(_) => return Err(format!("service {} is not running", service.name())),
                Err(e) => return Err(format!("service {}: {}", service.name(), e)),
            }
        }
        Ok(())
    }
}

/// The identifier of a state (its canonical files), for the journal.
pub(crate) fn state_id(state: &StateSet) -> String {
    journal::state_id(&state.settings.to_canonical(), &state.mail.to_canonical())
}

/// Stage the state files of an apply: validated, canonical, in
/// `<staging>/state/`, synced to disk before the commit.
fn stage_state(staging_dir: &Path, state: &StateSet) -> Result<(), String> {
    state.settings.validate().map_err(|e| format!("{e}"))?;
    state
        .mail
        .validate(&state.settings)
        .map_err(|e| format!("{e}"))?;
    let dir = staging_dir.join("state");
    fs::create_dir_all(&dir).map_err(|e| format!("{e}"))?;
    for (name, content) in [
        ("settings.toml", state.settings.to_canonical()),
        ("mail.toml", state.mail.to_canonical()),
    ] {
        use std::io::Write;
        let path = dir.join(name);
        let mut file = fs::File::create(&path).map_err(|e| format!("{e}"))?;
        file.write_all(content.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("{e}"))?;
        set_mode(&path, 0o600).map_err(|e| format!("{e}"))?;
    }
    Ok(())
}

/// The postfix reload, with the command's time limit (ticket E4-07,
/// step 10: a step that times out is a failed step).
async fn reload_mta<C: DockerControl>(control: &mut C) -> Result<(), ControlError> {
    match run_command_with_timeout(
        control,
        Service::Mta,
        KnownCommand::Reload,
        &[],
        KnownCommand::Reload.timeout(),
    )
    .await
    {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(ControlError::Timeout),
    }
}

/// The texthash map spec of a staged file as the containers
/// see it: the config volume is mounted at /config.
fn texthash_map_spec(staging_rel: &str, file_path: &str) -> String {
    format!("texthash:/config/{staging_rel}/{file_path}")
}

/// The files that are Postfix key/value texthash tables.
pub(crate) fn is_texthash_file(path: &str) -> bool {
    // Every generated Postfix table is a key/value texthash table
    // (relay_domains and relay_recipients carry `OK` values), so each
    // key can be looked up with postmap -q.
    matches!(
        path,
        "generated/postfix/relay_domains"
            | "generated/postfix/relay_recipients"
            | "generated/postfix/virtual_mailboxes"
            | "generated/postfix/recipient_bcc"
            | "generated/postfix/sender_login"
            | "generated/postfix/transport"
    )
}

/// Run a command with a time limit (ticket E4-07, step 10): a
/// step that times out is a failed step (ControlError::Timeout).
async fn run_command_with_timeout<C: DockerControl>(
    control: &mut C,
    service: Service,
    command: KnownCommand,
    validated_args: &[String],
    timeout: Duration,
) -> Result<Result<crate::docker::error::CommandOutput, ControlError>, ControlError> {
    run_command_with_input(control, service, command, validated_args, None, timeout).await
}

async fn run_command_with_input<C: DockerControl>(
    control: &mut C,
    service: Service,
    command: KnownCommand,
    validated_args: &[String],
    stdin: Option<String>,
    timeout: Duration,
) -> Result<Result<crate::docker::error::CommandOutput, ControlError>, ControlError> {
    let fut = control.run_command(service, command, validated_args, stdin);
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(result)) => Ok(Ok(result)),
        Ok(Err(e)) => Ok(Err(e)),
        Err(_) => Err(ControlError::Timeout),
    }
}

/// Pre-check (ticket E4-07, step 4), batched (ticket E4-08,
/// step 2): every key of every staged key/value table is found by
/// the mail server's own lookup tool (one command per table, the
/// keys on standard input), and every login of the live user file
/// exists in the mailbox server (one command per 200 names). The
/// users of the new set are checked after the swap, by the
/// verification.
async fn precheck<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
    old_set: &render::RenderedSet,
    staging_rel: &str,
) -> Result<(), String> {
    for file in &new_set.files {
        if !is_texthash_file(&file.path) {
            continue;
        }
        let keys: Vec<&str> = file
            .content
            .lines()
            .filter_map(|l| l.split_whitespace().next())
            .filter(|k| !k.starts_with('#'))
            .collect();
        if keys.is_empty() {
            continue;
        }
        let mut stdin = keys.join("\n");
        stdin.push('\n');
        let command = KnownCommand::QueryTableBatch {
            file: texthash_map_spec(staging_rel, &file.path),
        };
        let timeout = command.timeout();
        let output =
            match run_command_with_input(control, Service::Mta, command, &[], Some(stdin), timeout)
                .await
            {
                Ok(Ok(output)) => output,
                Ok(Err(e)) => return Err(format!("lookup in {} failed: {e:?}", file.path)),
                Err(_) => return Err(format!("lookup in {} timed out", file.path)),
            };
        let found: std::collections::HashSet<&str> = output
            .stdout
            .lines()
            .filter_map(|l| l.split('\t').next())
            .collect();
        if let Some(missing) = keys.iter().find(|k| !found.contains(**k)) {
            return Err(format!(
                "lookup of {missing} in {} failed (exit code {})",
                file.path, output.exit_code
            ));
        }
    }
    let logins: Vec<String> = crate::apply::verify::user_hashes(old_set)
        .into_iter()
        .filter(|(_, hash)| !hash.is_empty())
        .map(|(name, _)| name)
        .collect();
    for chunk in logins.chunks(crate::apply::verify::USERS_PER_LOOKUP) {
        // Dovecot re-reads its user file at most once a second (a file
        // swapped just before, for example by an apply killed right
        // after its swap): a failed lookup is repeated once in a later
        // second before it counts.
        let mut output = None;
        for attempt in 0..2 {
            if attempt > 0 {
                tokio::time::sleep(crate::apply::verify::USER_RECHECK_DELAY).await;
            }
            let command = KnownCommand::LookUpUserHomes {
                users: chunk.to_vec(),
            };
            let timeout = command.timeout();
            let answer =
                match run_command_with_timeout(control, Service::Imap, command, &[], timeout).await
                {
                    Ok(Ok(answer)) => answer,
                    Ok(Err(e)) => return Err(format!("user lookup failed: {e:?}")),
                    Err(_) => return Err("user lookup timed out".to_string()),
                };
            let ok = answer.exit_code == 0;
            output = Some(answer);
            if ok {
                break;
            }
        }
        let output = output.expect("one lookup ran");
        if output.exit_code != 0 {
            return Err(format!(
                "user lookup failed (exit code {}): {}",
                output.exit_code,
                output.stderr.trim()
            ));
        }
    }
    Ok(())
}

/// The free disk space check for the staging and the
/// previous snapshot (ticket E4-07, step 13).
fn check_disk_space(volume_root: &Path, required: u64) -> Result<(), String> {
    match fs4::free_space(volume_root) {
        Ok(free) if free >= required => Ok(()),
        Ok(free) => Err(format!(
            "not enough free disk space: {free} bytes free, {required} bytes required"
        )),
        Err(e) => Err(format!("cannot check free disk space: {e}")),
    }
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

fn write_file(dir: &Path, relative: &str, content: &str, mode: u32) -> std::io::Result<()> {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, content)?;
    set_mode(&path, mode)
}

fn copy_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst).map(|_| ())
}

pub(crate) fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk_files(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

/// Give the fake a live system that reads the executor's config
/// volume (ticket E4-08, part A): the mail server loads its tables at
/// a reload, the signer its domains at a restart, the mailbox server
/// its user file at each lookup, so the verification's lookups answer
/// what the services would.
#[cfg(test)]
fn script_verify_outputs(
    control: &mut crate::docker::fake::FakeDockerControl,
    executor: &Executor,
) {
    control.use_live_volume(&executor.volume_root);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::testutil::{base_settings, mailbox};
    use crate::docker::fake::{FailureInjection, FakeDockerControl};
    use crate::render;
    use crate::state::Domain;
    use std::fs;
    use std::path::Path;

    fn base_state() -> crate::apply::plan::StateSet {
        crate::apply::plan::testutil::base_state()
    }

    /// A state with one more mailbox (carol) in client.test.
    fn state_with_carol() -> crate::apply::plan::StateSet {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        let mail = crate::state::Mail {
            domains: vec![domain],
        };
        crate::apply::plan::StateSet {
            settings: base_settings(),
            mail,
        }
    }

    /// Create the volume root and write the live files of
    /// the base state into it (simulating the live system).
    fn setup_volume(root: &Path) -> crate::apply::plan::StateSet {
        let state = base_state();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = root.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        state
    }

    fn list_apply_dirs(root: &Path) -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with("apply-") {
                    names.push(entry.file_name().to_string_lossy().to_string());
                }
            }
        }
        names
    }

    #[tokio::test]
    async fn nothing_to_do() {
        let dir = std::env::temp_dir().join(format!(
            "exec-test-{}",
            std::thread::current().name().unwrap_or("t")
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = base_state();
        let executor = Executor::new(dir.clone());
        let mut control = FakeDockerControl::new();
        let result = executor.apply(&mut control, old.clone(), old).await;
        assert_eq!(result, ApplyResult::NothingToDo);
    }

    #[tokio::test]
    async fn apply_success_swaps_and_commits() {
        let dir = std::env::temp_dir().join(format!(
            "exec-test-{}",
            std::thread::current().name().unwrap_or("t")
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = setup_volume(&dir);
        let executor = Executor::new(dir.clone());
        let mut control = FakeDockerControl::new();
        let new = state_with_carol();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        // The live recipient_bcc contains carol.
        let content = fs::read_to_string(dir.join("generated/postfix/recipient_bcc")).unwrap();
        assert!(content.contains("carol@client.test"));
        // The state files are written (the commit).
        assert!(dir.join("settings.toml").exists());
        assert!(dir.join("mail.toml").exists());
        // The staging folders are cleaned up.
        assert!(list_apply_dirs(&dir).is_empty());
    }

    #[tokio::test]
    /// Deliberate breaks (ticket E4-08, step 4): each leaves the
    /// live system out of line with the claimed state; the
    /// verification catches it, the apply is rolled back, and the
    /// rollback verifies the previous state.
    async fn apply_with_a_break_is_rolled_back() {
        let breaks = [
            Break::SkipMtaReload,
            Break::WrongTableValue {
                file: "generated/postfix/recipient_bcc".to_string(),
                key: "carol@client.test".to_string(),
                value: "someone^client.test@copies.invalid".to_string(),
            },
            Break::DropUser {
                user: "carol@client.test".to_string(),
            },
        ];
        for (n, b) in breaks.into_iter().enumerate() {
            let dir = std::env::temp_dir().join(format!("exec-test-break-{n}"));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let old = setup_volume(&dir);
            let mut executor = Executor::new(dir.clone());
            executor.breaks = vec![b.clone()];
            let mut control = FakeDockerControl::new();
            script_verify_outputs(&mut control, &executor);
            let result = executor.apply(&mut control, old, state_with_carol()).await;
            match result {
                ApplyResult::FailedAndRolledBack { failing_step, .. } => {
                    assert_eq!(failing_step, "verify", "{b:?}");
                }
                other => panic!("{b:?}: expected FailedAndRolledBack, got {other:?}"),
            }
            // The live files are the old state again, and nothing
            // was committed.
            let content = fs::read_to_string(dir.join("generated/postfix/recipient_bcc")).unwrap();
            assert!(!content.contains("carol@client.test"), "{b:?}");
            assert!(!dir.join("settings.toml").exists(), "{b:?}");
        }
    }

    #[tokio::test]
    async fn apply_failure_after_swap_rolls_back() {
        // First count the control calls of a successful
        // apply: the reload is the last call.
        let count_dir = std::env::temp_dir().join("exec-count-reload");
        let _ = fs::remove_dir_all(&count_dir);
        fs::create_dir_all(&count_dir).unwrap();
        let old = setup_volume(&count_dir);
        let executor = Executor::new(count_dir.clone());
        let mut control = FakeDockerControl::new();
        let new = state_with_carol();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        let reload_index = control
            .calls
            .iter()
            .rposition(|c| matches!(&c.command, KnownCommand::Reload))
            .expect("a reload call must happen");
        assert!(reload_index > 0);

        // Now a fresh volume with the failure injected at
        // the reload call only.
        let dir = std::env::temp_dir().join("exec-rollback-reload");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = setup_volume(&dir);
        let executor = Executor::new(dir.clone());
        let mut control = FakeDockerControl::new();
        control.set_failure_injection(FailureInjection::AtCall(reload_index));
        script_verify_outputs(&mut control, &executor);
        let new = state_with_carol();
        let result = executor.apply(&mut control, old, new).await;
        match result {
            ApplyResult::FailedAndRolledBack { failing_step, .. } => {
                assert!(
                    failing_step.contains("reload"),
                    "unexpected step: {failing_step}"
                );
            }
            other => panic!("expected FailedAndRolledBack, got {other:?}"),
        }
        // The live files are restored to the old state.
        let content = fs::read_to_string(dir.join("generated/postfix/recipient_bcc")).unwrap();
        assert!(!content.contains("carol@client.test"));
        // The state files are not written (the commit did not
        // happen).
        assert!(!dir.join("settings.toml").exists());
    }

    #[tokio::test]
    async fn rollback_keeps_the_files_outside_the_render() {
        // The config volume holds more than the render: the
        // committed state files of the last apply. A rollback
        // removes only rendered files the old state lacks.
        let dir = std::env::temp_dir().join("exec-rollback-keeps-state");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = setup_volume(&dir);
        fs::write(dir.join("settings.toml"), "committed settings").unwrap();
        fs::write(dir.join("mail.toml"), "committed mail").unwrap();
        let executor = Executor::new(dir.clone());
        let mut control = FakeDockerControl::new();
        // Fail at the first reload. The pre-check outputs are scripted
        // so that the apply reaches the swap and the reload (without
        // them the pre-check failed, before any change: this test then
        // passed without a rollback, ticket E5-06).
        script_verify_outputs(&mut control, &executor);
        control.set_failure_injection(FailureInjection::FirstOfCommand(KnownCommand::Reload));
        let result = executor.apply(&mut control, old, state_with_carol()).await;
        // The injected reload failure also hits the rollback's
        // reload; the file restore runs in both outcomes.
        assert!(
            matches!(
                result,
                ApplyResult::FailedAndRolledBack { .. }
                    | ApplyResult::FailedAndRollbackFailed { .. }
            ),
            "expected a rolled-back failure, got {result:?}"
        );
        assert_eq!(
            fs::read_to_string(dir.join("settings.toml")).unwrap(),
            "committed settings"
        );
        assert_eq!(
            fs::read_to_string(dir.join("mail.toml")).unwrap(),
            "committed mail"
        );
    }
}

#[cfg(test)]
mod tests3 {
    use super::*;
    use crate::apply::plan::testutil::{base_settings, mailbox};
    use crate::docker::fake::{FailureInjection, FakeDockerControl};
    use crate::render;
    use crate::state::Domain;

    #[tokio::test]
    async fn precheck_failure_stops_before_any_live_change() {
        let dir = std::env::temp_dir().join("exec-test-precheck");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Live files of the base state.
        let state = crate::apply::plan::testutil::base_state();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = dir.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        let mut control = FakeDockerControl::new();
        control.set_failure_injection(FailureInjection::AtCall(0));
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        let new = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        };
        let executor = Executor::new(dir.clone());
        let result = executor.apply(&mut control, state, new).await;
        match result {
            ApplyResult::FailedBeforeChange { failing_step, .. } => {
                assert_eq!(failing_step, "precheck");
            }
            other => panic!("expected FailedBeforeChange, got {other:?}"),
        }
        // No live file changed (the pre-check stopped the
        // pipeline before anything live changed) and no
        // state file was written.
        let content = fs::read_to_string(dir.join("generated/postfix/recipient_bcc")).unwrap();
        assert!(!content.contains("carol@client.test"));
        assert!(!dir.join("settings.toml").exists());
    }

    /// A failing dovecot user lookup (LookUpUser) during
    /// the pre-check also stops the pipeline before
    /// anything live changed.
    #[tokio::test]
    async fn precheck_user_lookup_failure_stops_before_any_live_change() {
        // The new state: base plus one mailbox (carol).
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        let new = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        };
        let state = crate::apply::plan::testutil::base_state();

        // Find the index of the first LookUpUser call by
        // counting the calls of a successful apply.
        let count_dir = std::env::temp_dir().join("exec-count-userlookup");
        let _ = fs::remove_dir_all(&count_dir);
        fs::create_dir_all(&count_dir).unwrap();
        let count_set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &count_set.files {
            let path = count_dir.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        let mut count_control = FakeDockerControl::new();
        let count_executor = Executor::new(count_dir.clone());
        script_verify_outputs(&mut count_control, &count_executor);
        let count_result = count_executor
            .apply(&mut count_control, state.clone(), new.clone())
            .await;
        assert!(count_result.is_applied_and_verified(), "{count_result:?}");
        let user_index = count_control
            .calls
            .iter()
            .position(|c| matches!(&c.command, KnownCommand::LookUpUserHomes { .. }))
            .expect("a user lookup must happen");
        // A volume with the live files of the base state.
        let dir = std::env::temp_dir().join("exec-test-precheck-user");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = dir.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        let mut control = FakeDockerControl::new();
        control.set_failure_injection(FailureInjection::AtCall(user_index));
        let executor = Executor::new(dir.clone());
        let result = executor.apply(&mut control, state, new).await;
        match result {
            ApplyResult::FailedBeforeChange { failing_step, .. } => {
                assert_eq!(failing_step, "precheck");
            }
            other => panic!("expected FailedBeforeChange, got {other:?}"),
        }
        // No live file changed and no state file written.
        let content = fs::read_to_string(dir.join("generated/postfix/recipient_bcc")).unwrap();
        assert!(!content.contains("carol@client.test"));
        assert!(!dir.join("settings.toml").exists());
    }
}

#[cfg(test)]
mod tests_matrix {
    use super::*;
    use crate::apply::plan::testutil::{base_settings, mailbox};
    use crate::docker::fake::{FailureInjection, FakeDockerControl};
    use crate::render;
    use crate::state::Domain;
    use std::fs;

    fn state_with_carol() -> crate::apply::plan::StateSet {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        }
    }

    fn setup_volume(root: &Path) -> crate::apply::plan::StateSet {
        let state = crate::apply::plan::testutil::base_state();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = root.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        state
    }

    fn snapshot_files(root: &Path) -> Vec<(String, String)> {
        let mut files = Vec::new();
        let mut all = walk_files(root);
        all.sort();
        for path in all {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .to_string();
            // The previous snapshot is kept after a
            // failed apply (by design), and the journal
            // records every apply.
            if relative.starts_with("settings.toml")
                || relative.starts_with("mail.toml")
                || relative.starts_with("previous/")
                || relative == crate::apply::journal::JOURNAL_FILE_NAME
            {
                continue;
            }
            let content = fs::read_to_string(&path).unwrap();
            files.push((relative, content));
        }
        files
    }

    /// The fault-injection matrix: for every control call
    /// index of a representative plan (base -> base plus
    /// one mailbox), inject a failure at that index and
    /// check that the live files are restored to the old
    /// state (rolled back) and the state files are not
    /// written.
    #[tokio::test]
    async fn failure_at_every_control_call_is_rolled_back() {
        // A base volume, used as the expected snapshot.
        let base_dir = std::env::temp_dir().join("exec-matrix-base");
        let _ = fs::remove_dir_all(&base_dir);
        fs::create_dir_all(&base_dir).unwrap();
        let _ = setup_volume(&base_dir);
        let expected = snapshot_files(&base_dir);

        // First find the number of control calls of a
        // successful apply.
        let count_dir = std::env::temp_dir().join("exec-matrix-count");
        let _ = fs::remove_dir_all(&count_dir);
        fs::create_dir_all(&count_dir).unwrap();
        let old = setup_volume(&count_dir);
        let new = state_with_carol();
        let executor = Executor::new(count_dir.clone());
        let mut control = FakeDockerControl::new();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        let call_count = control.call_count();
        assert!(
            call_count > 0,
            "the representative plan must use the control layer"
        );

        for n in 0..call_count {
            let dir = std::env::temp_dir().join(format!("exec-matrix-{}", n));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let old = setup_volume(&dir);
            let mut control = FakeDockerControl::new();
            control.set_failure_injection(FailureInjection::AtCall(n));
            let executor = Executor::new(dir.clone());
            let result = executor.apply(&mut control, old, state_with_carol()).await;
            assert!(
                !result.is_applied_and_verified(),
                "failure at call {n} must fail the apply"
            );
            // The live files are unchanged (rolled back
            // or stopped before the swap).
            assert_eq!(
                snapshot_files(&dir),
                expected,
                "failure at call {n} must leave the live files equal to the snapshot"
            );
            // No state file was written.
            assert!(!dir.join("settings.toml").exists());
            assert!(!dir.join("mail.toml").exists());
        }
    }
}

#[cfg(test)]
mod tests_progress {
    use super::*;
    use crate::apply::plan::testutil::{base_settings, mailbox};
    use crate::docker::fake::FakeDockerControl;
    use crate::render;
    use crate::state::Domain;

    #[tokio::test]
    async fn progress_shows_the_plan_steps() {
        let dir = std::env::temp_dir().join("exec-test-progress");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Live files of the base state.
        let state = crate::apply::plan::testutil::base_state();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = dir.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        let new = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        };
        let progress = crate::apply::exec::progress::Handle::default();
        let executor = Executor::new(dir).with_progress(progress.clone());
        let mut control = FakeDockerControl::new();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, state, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        let progress = progress.lock().await.clone();
        assert!(progress.current.is_none());
        assert!(progress
            .completed
            .contains(&"write:generated/postfix/recipient_bcc".to_string()));
        assert!(progress.completed.contains(&"reload:mta".to_string()));
        assert!(progress.completed.contains(&"commit".to_string()));
        assert!(progress.failed.is_none());
    }
}

#[cfg(test)]
mod tests4 {
    use super::*;
    use crate::apply::plan::testutil::{base_settings, mailbox};
    use crate::docker::error::{CommandOutput, ControlError};
    use crate::docker::fake::{FailureInjection, FakeDockerControl};
    use crate::docker::interface::{DockerControl, ServiceInfo};
    use crate::docker::known_commands::KnownCommand;
    use crate::docker::service::Service;
    use crate::render;
    use crate::state::Domain;
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    fn base_state() -> crate::apply::plan::StateSet {
        crate::apply::plan::testutil::base_state()
    }

    fn state_with_carol() -> crate::apply::plan::StateSet {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        }
    }

    fn setup_volume(root: &Path) -> crate::apply::plan::StateSet {
        let state = base_state();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = root.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        state
    }

    /// The free disk space check: a requirement above the
    /// free space is refused, a small requirement passes.
    #[test]
    fn disk_check_requires_enough_space() {
        let dir = std::env::temp_dir().join("exec-disk-check");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Not `free + 1`: parallel tests delete files, so the
        // free space can grow between reading it and the check.
        assert!(check_disk_space(&dir, 0).is_ok());
        assert!(check_disk_space(&dir, u64::MAX).is_err());
    }

    /// When a step of the rollback fails (here: the
    /// rollback reload), the pipeline continues with the
    /// remaining rollback steps, returns the
    /// "rollback failed" result and sets the persistent
    /// inconsistent marker.
    #[tokio::test]
    async fn rollback_failure_returns_rollback_failed_and_sets_the_marker() {
        let progress = crate::apply::exec::progress::Handle::default();
        let dir = std::env::temp_dir().join("exec-rollback-fail");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = setup_volume(&dir);
        // Simulate the snapshot: copy the live files
        // into previous/.
        let old_set = render::render_set(&old.settings, &old.mail, &[]);
        for file in &old_set.files {
            let src = dir.join(&file.path);
            let dst = dir.join("previous").join(&file.path);
            fs::create_dir_all(dst.parent().unwrap()).unwrap();
            fs::copy(&src, &dst).unwrap();
        }
        let new = state_with_carol();
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        // A control that fails its first call (the
        // rollback reload).
        let mut control = FakeDockerControl::new();
        control.set_failure_injection(FailureInjection::AtCall(0));
        let executor = Executor::new(dir.clone()).with_progress(progress.clone());
        let result = executor
            .rollback_after_swap(
                &mut control,
                &old_set,
                &render::render_set(&new.settings, &new.mail, &[]),
                &crate::apply::plan::build_plan(&change_set),
                "swap:generated/postfix/recipient_bcc".to_string(),
                "swap failed".to_string(),
                &[],
            )
            .await;
        match result {
            ApplyResult::FailedAndRollbackFailed { failing_step, .. } => {
                assert!(
                    failing_step.contains("reload"),
                    "unexpected step: {failing_step}"
                );
            }
            other => panic!("expected FailedAndRollbackFailed, got {other:?}"),
        }
        // The inconsistent marker is set.
        assert!(progress.lock().await.inconsistent);
        // The previous snapshot itself is kept.
        assert!(dir
            .join("previous/generated/postfix/recipient_bcc")
            .exists());
    }

    /// A control that sleeps in inspect: with a total
    /// timeout smaller than the sleep, the apply is
    /// refused (timed out).
    struct SlowInspectControl {
        inner: FakeDockerControl,
        delay: Duration,
    }

    impl DockerControl for SlowInspectControl {
        async fn run_command(
            &mut self,
            service: Service,
            command: crate::docker::known_commands::KnownCommand,
            validated_args: &[String],
            stdin: Option<String>,
        ) -> Result<CommandOutput, ControlError> {
            self.inner
                .run_command(service, command, validated_args, stdin)
                .await
        }

        async fn restart(
            &mut self,
            service: Service,
            wait_healthy: bool,
            timeout: Duration,
        ) -> Result<(), ControlError> {
            self.inner.restart(service, wait_healthy, timeout).await
        }

        async fn inspect(&mut self, service: Service) -> Result<ServiceInfo, ControlError> {
            tokio::time::sleep(self.delay).await;
            self.inner.inspect(service).await
        }

        async fn read_logs(
            &mut self,
            service: Service,
            max_lines: usize,
        ) -> Result<String, ControlError> {
            self.inner.read_logs(service, max_lines).await
        }
    }

    /// The total time limit: with a total timeout smaller
    /// than the sleep in inspect, the apply is refused.
    #[tokio::test]
    async fn apply_times_out_when_the_total_limit_is_exceeded() {
        let dir = std::env::temp_dir().join("exec-timeout");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = setup_volume(&dir);
        let new = state_with_carol();
        let mut executor = Executor::new(dir.clone());
        executor.total_timeout = Duration::from_millis(100);
        let mut control = SlowInspectControl {
            inner: FakeDockerControl::new(),
            delay: Duration::from_millis(500),
        };
        let result = executor.apply(&mut control, old, new).await;
        match result {
            ApplyResult::Refused { reason } => {
                assert!(reason.contains("timed out"), "unexpected reason: {reason}");
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// A control that sleeps in run_command.
    struct SlowRunControl {
        inner: FakeDockerControl,
        delay: Duration,
    }

    impl DockerControl for SlowRunControl {
        async fn run_command(
            &mut self,
            service: Service,
            command: KnownCommand,
            validated_args: &[String],
            stdin: Option<String>,
        ) -> Result<CommandOutput, ControlError> {
            tokio::time::sleep(self.delay).await;
            self.inner
                .run_command(service, command, validated_args, stdin)
                .await
        }

        async fn restart(
            &mut self,
            service: Service,
            wait_healthy: bool,
            timeout: Duration,
        ) -> Result<(), ControlError> {
            self.inner.restart(service, wait_healthy, timeout).await
        }

        async fn inspect(&mut self, service: Service) -> Result<ServiceInfo, ControlError> {
            self.inner.inspect(service).await
        }

        async fn read_logs(
            &mut self,
            service: Service,
            max_lines: usize,
        ) -> Result<String, ControlError> {
            self.inner.read_logs(service, max_lines).await
        }
    }

    /// A command that takes longer than the command's
    /// timeout is reported as a timeout.
    #[tokio::test]
    async fn command_timeout_is_reported() {
        let mut control = SlowRunControl {
            inner: FakeDockerControl::new(),
            delay: Duration::from_millis(300),
        };
        let result = run_command_with_timeout(
            &mut control,
            Service::Mta,
            KnownCommand::Reload,
            &[],
            Duration::from_millis(50),
        )
        .await;
        assert!(
            matches!(result, Err(ControlError::Timeout)),
            "expected a timeout, got {result:?}"
        );
    }
}

#[cfg(test)]
mod tests_delete {
    use super::*;
    use crate::apply::plan::testutil::{base_settings, mailbox};
    use crate::docker::fake::{FailureInjection, FakeDockerControl};
    use crate::docker::known_commands::KnownCommand;
    use crate::state::Domain;
    use std::fs;
    use std::path::Path;

    /// A base state (alice, bob) with bob removed.
    fn state_without_bob() -> crate::apply::plan::StateSet {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice")],
        };
        crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        }
    }

    /// Create the volume root and write the live files of
    /// the base state into it.
    fn setup_volume(root: &Path) -> crate::apply::plan::StateSet {
        let state = crate::apply::plan::testutil::base_state();
        let set = render::render_set(&state.settings, &state.mail, &[]);
        for file in &set.files {
            let path = root.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        state
    }

    #[tokio::test]
    async fn apply_removes_mailbox_deletes_pending() {
        let dir = std::env::temp_dir().join("exec-test-delete-pending");
        let _ = fs::remove_dir_all(&dir);
        let old = setup_volume(&dir);
        let executor = Executor::new(dir.clone());
        let mut control = FakeDockerControl::new();
        let new = state_without_bob();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        // A DeleteMailbox call was made for bob.
        assert!(control
            .calls
            .iter()
            .any(|c| matches!(&c.command, KnownCommand::DeleteMailbox { .. })));
        // The pending-deletions file is empty after the
        // successful deletion.
        let content = fs::read_to_string(dir.join("pending-deletions")).unwrap();
        assert!(content.is_empty());
    }

    #[tokio::test]
    async fn apply_removes_mailbox_delete_fails() {
        let dir = std::env::temp_dir().join("exec-test-delete-pending-fail");
        let _ = fs::remove_dir_all(&dir);
        let old = setup_volume(&dir);
        let executor = Executor::new(dir.clone());
        let mut control = FakeDockerControl::new();
        control.set_failure_injection(FailureInjection::FirstOfCommand(
            KnownCommand::DeleteMailbox {
                pairs: vec![("client.test".to_string(), "bob".to_string())],
            },
        ));
        let new = state_without_bob();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        match result {
            ApplyResult::AppliedWithWarnings { warnings, .. } => {
                assert_eq!(
                    warnings,
                    vec!["delete-mailbox for client.test:bob failed".to_string()]
                );
            }
            other => panic!("expected AppliedWithWarnings, got {other:?}"),
        }
        // The pending file still contains the line.
        let content = fs::read_to_string(dir.join("pending-deletions")).unwrap();
        assert_eq!(content, "client.test:bob\n");
    }
}

#[cfg(test)]
mod tests_keys {
    use super::*;
    use crate::apply::keys::{key_dir, key_paths};
    use crate::apply::plan::testutil::{base_state, mailbox};
    use crate::docker::fake::FakeDockerControl;
    use crate::state::Domain;
    use std::fs;
    use std::path::Path;

    /// A state with alice only (bob removed).
    fn state_without_bob() -> crate::apply::plan::StateSet {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice")],
        };
        crate::apply::plan::StateSet {
            settings: base_state().settings,
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        }
    }

    /// A state without any domain.
    fn state_without_domains() -> crate::apply::plan::StateSet {
        crate::apply::plan::StateSet {
            settings: base_state().settings,
            mail: crate::state::Mail {
                domains: Vec::new(),
            },
        }
    }

    /// A state with one extra domain (new.test with alice).
    fn state_with_new_domain() -> crate::apply::plan::StateSet {
        let domain = Domain {
            domain: "new.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice")],
        };
        let mut state = base_state();
        state.mail.domains.push(domain);
        state
    }

    /// Create the volume root (volume_root = root/config) and
    /// write the live files of the base state into it, with
    /// the keys already in root/dkim-keys.
    fn setup_volume(root: &Path) -> crate::apply::plan::StateSet {
        let state = base_state();
        let keys = crate::apply::keys::signing_keys(&state, &root.join("dkim-keys"));
        let set = render::render_set(&state.settings, &state.mail, &keys);
        for file in &set.files {
            let path = root.join("config").join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, &file.content).unwrap();
        }
        state
    }

    fn pre_create_key(root: &Path, domain: &str) {
        let keys_dir = root.join("dkim-keys");
        let (pem, txt) = key_paths(&keys_dir, domain);
        fs::create_dir_all(pem.parent().unwrap()).unwrap();
        fs::write(&pem, "key").unwrap();
        fs::write(&txt, "record").unwrap();
    }

    #[tokio::test]
    async fn apply_skips_the_key_of_a_domain_that_already_has_one() {
        let root = std::env::temp_dir().join("exec-test-keys-idem");
        let _ = fs::remove_dir_all(&root);
        // Pre-create the keys of client.test and new.test.
        pre_create_key(&root, "client.test");
        pre_create_key(&root, "new.test");
        let old = setup_volume(&root);
        // The change: add a domain (new.test).
        let new = state_with_new_domain();
        let executor = Executor::new(root.join("config"));
        let mut control = FakeDockerControl::new();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        // No key generator was run: both keys already
        // existed (idempotence).
        assert!(control.calls.iter().all(|c| !matches!(
            &c.command,
            crate::docker::known_commands::KnownCommand::RunKeyGenerator { .. }
        )));
    }

    #[tokio::test]
    async fn apply_deletes_the_key_of_a_removed_domain() {
        let root = std::env::temp_dir().join("exec-test-keys-delete");
        let _ = fs::remove_dir_all(&root);
        pre_create_key(&root, "client.test");
        let old = setup_volume(&root);
        let new = state_without_domains();
        let executor = Executor::new(root.join("config"));
        let mut control = FakeDockerControl::new();
        script_verify_outputs(&mut control, &executor);
        let result = executor.apply(&mut control, old, new).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
        // The key folder of client.test is removed.
        assert!(!key_dir(&root.join("dkim-keys"), "client.test").exists());
    }
}
