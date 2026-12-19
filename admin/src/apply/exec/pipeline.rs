#![allow(dead_code)]

use crate::apply::exec::lock;
use crate::apply::exec::result::ApplyResult;
use crate::apply::plan::build_plan;
use crate::apply::plan::change::ChangeSet;
use crate::apply::plan::compute_change_set;
use crate::apply::plan::steps::Action;
use crate::apply::plan::StateSet;
use crate::docker::error::ControlError;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use crate::render;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
/// swap, reloads, commit) against a "config volume"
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
    /// The deliberate breaks of a test.
    #[cfg(test)]
    pub breaks: Vec<Break>,
    /// The progress this executor publishes (the global one
    /// by default, see `with_progress`).
    pub progress: crate::apply::exec::progress::Handle,
}

impl Executor {
    pub fn new(volume_root: PathBuf) -> Self {
        let keys_dir = crate::apply::keys::keys_dir_for(&volume_root);
        Self {
            volume_root,
            keys_dir,
            total_timeout: TOTAL_TIMEOUT,
            progress: crate::apply::exec::progress::global(),
            #[cfg(test)]
            breaks: Vec::new(),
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
        logins: &[crate::apply::verify::Login],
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
        let result = match tokio::time::timeout(
            self.total_timeout,
            self.run_locked(control, old, new, &change_set, logins),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => ApplyResult::Refused {
                reason: "the apply timed out (the total time limit was exceeded)".to_string(),
            },
        };
        drop(lock);
        result
    }

    async fn run_locked<C: DockerControl>(
        &self,
        control: &mut C,
        old: StateSet,
        new: StateSet,
        change_set: &ChangeSet,
        logins: &[crate::apply::verify::Login],
    ) -> ApplyResult {
        // 0. Resource checks before starting (ticket
        //    E4-07, step 13): every required service must
        //    be running.
        if let Err(reason) = self.check_resources(control).await {
            return ApplyResult::Refused { reason };
        }
        // 2.5 The plan (ticket E4-06) and the progress:
        //    the current step is set to each plan step.
        let plan = build_plan(change_set);
        self.progress.lock().await.begin();
        for step in &plan.steps {
            self.progress.lock().await.set_current(&step.name);
        }
        // The keys volume of this apply (ticket
        // E4-08, part B): the key folder of a domain is
        // <keys_dir>/<domain> in the dedicated keys
        // volume (technical.md section 4.3).
        let keys_dir = &self.keys_dir;
        // The domains whose key this run created (for
        // the rollback of a key created for an apply
        // that rolls back).
        let mut created_keys: Vec<String> = Vec::new();

        // The live set: the old state with the keys that are
        // in the keys volume before this run.
        let old_keys = crate::apply::keys::signing_keys(&old, keys_dir);
        let old_set = render::render_set(&old.settings, &old.mail, &old_keys);

        // The create-key steps (ticket E4-08, part B):
        // create the key of a domain that is added by
        // this change and does not have one yet. A key
        // is created only when its folder is absent
        // (idempotence). The keys are created before the
        // render, because the signer tables list them;
        // nothing live has changed yet, so a failure only
        // removes the keys this run created.
        for step in &plan.steps {
            if let Action::CreateKey = step.action {
                let domain = step.data.clone();
                if crate::apply::keys::key_present(keys_dir, &domain) {
                    continue;
                }
                match crate::apply::keys::create_key(control, keys_dir, &domain).await {
                    Ok(()) => {
                        created_keys.push(domain);
                    }
                    Err(e) => {
                        for k in &created_keys {
                            let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
                        }
                        self.progress
                            .lock()
                            .await
                            .fail(&format!("create-key:{domain}"), &e);
                        return ApplyResult::FailedAndRolledBack {
                            failing_step: format!("create-key:{}", domain),
                            error: e,
                        };
                    }
                }
            }
        }

        // The new set: the new state with the keys of the
        // keys volume (including the ones just created).
        let new_keys = crate::apply::keys::signing_keys(&new, keys_dir);
        let new_set = render::render_set(&new.settings, &new.mail, &new_keys);

        // 2.6 Resource check (ticket E4-07, step 13): the
        //    staging and the previous snapshot need disk
        //    space in the config volume.
        let required: u64 = new_set
            .files
            .iter()
            .map(|f| f.content.len() as u64)
            .sum::<u64>()
            + old_set
                .files
                .iter()
                .map(|f| f.content.len() as u64)
                .sum::<u64>();
        if let Err(reason) = check_disk_space(&self.volume_root, required) {
            for k in &created_keys {
                let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
            }
            return ApplyResult::Refused { reason };
        }

        // 3. Stage the new generated set in a staging folder
        //    named by a unique apply identifier.
        let staging_id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        let staging_rel = format!("apply-{}", staging_id);
        let staging_dir = self.volume_root.join(&staging_rel);
        for file in &new_set.files {
            if let Err(e) = write_file(&staging_dir, &file.path, &file.content, file.mode) {
                return ApplyResult::FailedAndRollbackFailed {
                    failing_step: format!("stage:{}", file.path),
                    error: format!("{e:?}"),
                };
            }
        }

        // 4. Pre-check: run the pre-check commands of the
        //    apply sequence table against the staged files
        //    in the containers that read them (for example,
        //    look up the known keys in the staged tables
        //    through the mail server's own lookup tool). A
        //    staged file that cannot be read stops the
        //    pipeline before anything live changed.
        if let Err(reason) = precheck(control, &new_set, &old, &staging_rel).await {
            let _ = fs::remove_dir_all(&staging_dir);
            for k in &created_keys {
                let _ = crate::apply::keys::delete_key_folder(keys_dir, k);
            }
            return ApplyResult::FailedAndRollbackFailed {
                failing_step: "precheck".to_string(),
                error: reason,
            };
        }

        // 5. Snapshot the live files (the old rendered set)
        //    into the previous folder, before any swap.
        let previous_dir = self.volume_root.join("previous");
        for file in &old_set.files {
            let src = self.volume_root.join(&file.path);
            if !src.exists() {
                return ApplyResult::FailedAndRollbackFailed {
                    failing_step: format!("snapshot:{}", file.path),
                    error: "live file missing".to_string(),
                };
            }
            if let Err(e) = copy_file(&src, &previous_dir.join(&file.path)) {
                return ApplyResult::FailedAndRollbackFailed {
                    failing_step: format!("snapshot:{}", file.path),
                    error: format!("{e:?}"),
                };
            }
            // Verify the copy (compare the checksums).
            if let (Ok(a), Ok(b)) = (fs::read(&src), fs::read(previous_dir.join(&file.path))) {
                if a != b {
                    return ApplyResult::FailedAndRollbackFailed {
                        failing_step: format!("snapshot:{}", file.path),
                        error: "snapshot copy differs".to_string(),
                    };
                }
            }
        }

        // 5. Swap: move each staged file into its live place
        //    with an atomic rename.
        for file in &new_set.files {
            let src = staging_dir.join(&file.path);
            let dst = self.volume_root.join(&file.path);
            if let Some(parent) = dst.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    return self
                        .rollback_after_swap(
                            control,
                            old,
                            &old_set,
                            &new_set,
                            change_set,
                            format!("swap:{}", file.path),
                            format!("{e:?}"),
                            &created_keys,
                        )
                        .await;
                }
            }
            if let Err(e) = fs::rename(&src, &dst) {
                return self
                    .rollback_after_swap(
                        control,
                        old,
                        &old_set,
                        &new_set,
                        change_set,
                        format!("swap:{}", file.path),
                        format!("{e:?}"),
                        &created_keys,
                    )
                    .await;
            }
        }
        // Files that the new state removes.
        for file in &old_set.files {
            if !new_set.files.iter().any(|n| n.path == file.path) {
                let dst = self.volume_root.join(&file.path);
                if dst.exists() {
                    if let Err(e) = fs::remove_file(&dst) {
                        return self
                            .rollback_after_swap(
                                control,
                                old,
                                &old_set,
                                &new_set,
                                change_set,
                                format!("remove:{}", file.path),
                                format!("{e:?}"),
                                &created_keys,
                            )
                            .await;
                    }
                }
            }
        }

        #[cfg(test)]
        self.apply_file_breaks();

        // 5.5 The write steps are done (the files were
        //    swapped).
        for step in &plan.steps {
            if matches!(step.action, Action::WriteGeneratedFiles) {
                self.progress.lock().await.complete(&step.name);
            }
        }

        // 6. Reload the services in plan order (the reload
        //    steps of the plan).
        for step in &plan.steps {
            if let Action::Reload(service) = step.action {
                #[cfg(test)]
                if self.breaks.contains(&Break::SkipMtaReload) {
                    continue;
                }
                // KnownCommand::Reload is the postfix reload
                // (mta); the dovecot reload has no known
                // command (recorded question).
                if service == crate::docker::service::Service::Mta {
                    let outcome = match run_command_with_timeout(
                        control,
                        service,
                        KnownCommand::Reload,
                        &[],
                        KnownCommand::Reload.timeout(),
                    )
                    .await
                    {
                        Ok(Ok(_)) => None,
                        Ok(Err(e)) => Some(e),
                        Err(_) => Some(ControlError::Timeout),
                    };
                    if let Some(e) = outcome {
                        return self
                            .rollback_after_swap(
                                control,
                                old,
                                &old_set,
                                &new_set,
                                change_set,
                                step.name.clone(),
                                format!("{e:?}"),
                                &created_keys,
                            )
                            .await;
                    }
                }
            }
        }

        // 6.2 Restart the services in plan order (the
        //    restart steps of the plan: the signer reads its
        //    tables and keys at start-up only, technical.md
        //    section 3.4).
        for step in &plan.steps {
            if let Action::Restart(service) = step.action {
                #[cfg(test)]
                if self.breaks.contains(&Break::SkipSignerRestart) {
                    continue;
                }
                if let Err(e) = control.restart(service, true, RESTART_TIMEOUT).await {
                    return self
                        .rollback_after_swap(
                            control,
                            old,
                            &old_set,
                            &new_set,
                            change_set,
                            step.name.clone(),
                            format!("{e:?}"),
                            &created_keys,
                        )
                        .await;
                }
            }
        }

        for step in &plan.steps {
            if matches!(step.action, Action::Reload(_) | Action::Restart(_)) {
                self.progress.lock().await.complete(&step.name);
            }
        }

        // 6.5 Verification (ticket E4-08, part A): the
        //    structure, the lookup and the login checks
        //    of the new state against the live services.
        let coverage = match crate::apply::verify::verify(control, &old_set, &new_set, logins).await
        {
            Ok(coverage) => coverage,
            Err(reason) => {
                return self
                    .rollback_after_swap(
                        control,
                        old,
                        &old_set,
                        &new_set,
                        change_set,
                        "verify".to_string(),
                        reason,
                        &created_keys,
                    )
                    .await;
            }
        };

        // Pending deletions (ticket E4-08, part C): before
        // the commit, write the list of mailbox data that
        // must be deleted after it.
        let pending: Vec<(String, String)> = plan
            .steps
            .iter()
            .filter(|s| matches!(s.action, Action::DeleteMailboxData))
            .filter_map(|s| crate::apply::delete::parse_line(&s.data))
            .collect();
        if let Err(e) = crate::apply::delete::write_pending(&self.volume_root, &pending) {
            return self
                .rollback_after_swap(
                    control,
                    old,
                    &old_set,
                    &new_set,
                    change_set,
                    "pending-deletions".to_string(),
                    format!("{e:?}"),
                    &created_keys,
                )
                .await;
        }

        // 7. Commit: write the new state file (the commit
        //    point). This is the only place the state file is
        //    written.
        let settings_path = self.volume_root.join("settings.toml");
        let mail_path = self.volume_root.join("mail.toml");
        if let Err(e) = new.settings.write_file(&settings_path) {
            return self
                .rollback_after_swap(
                    control,
                    old,
                    &old_set,
                    &new_set,
                    change_set,
                    "commit".to_string(),
                    format!("{e:?}"),
                    &created_keys,
                )
                .await;
        }
        if let Err(e) = new.mail.write_file(&mail_path, &new.settings) {
            return self
                .rollback_after_swap(
                    control,
                    old,
                    &old_set,
                    &new_set,
                    change_set,
                    "commit".to_string(),
                    format!("{e:?}"),
                    &created_keys,
                )
                .await;
        }

        // 8. Cleanup: delete the staging folder.
        let _ = fs::remove_dir_all(&staging_dir);

        self.progress.lock().await.complete("commit");

        // Mail-data deletion (ticket E4-08, part C): after
        // the commit, delete the mailbox data listed in
        // the pending-deletions file.
        let outcome =
            crate::apply::delete::delete_pending(control, &self.volume_root, &new, &pending).await;
        // Key deletion (ticket E4-08, part B): for each
        // delete-key step, delete the domain's key
        // folder (last, after the commit).
        let keys_dir = &self.keys_dir;
        let mut warnings: Vec<String> = outcome.warnings;
        for step in &plan.steps {
            if let Action::DeleteKey = step.action {
                let domain = &step.data;
                if let Err(e) = crate::apply::keys::delete_key_folder(keys_dir, domain) {
                    warnings.push(format!("delete key folder {domain}: {e}"));
                }
            }
        }
        if !warnings.is_empty() {
            return ApplyResult::AppliedWithWarnings { coverage, warnings };
        }
        ApplyResult::AppliedAndVerified { coverage }
    }

    /// Roll back after the swap began: restore the snapshot
    /// files, remove the files that the old state does not
    /// have, and reload the services in the reverse order of
    /// the plan.
    #[allow(clippy::too_many_arguments)]
    async fn rollback_after_swap<C: DockerControl>(
        &self,
        control: &mut C,
        _old: StateSet,
        old_set: &render::RenderedSet,
        from_set: &render::RenderedSet,
        change_set: &ChangeSet,
        failing_step: String,
        error: String,
        created_keys: &[String],
    ) -> ApplyResult {
        // Remove the keys this run created (a key
        // created for an apply that rolls back must
        // be removed).
        let keys_dir = &self.keys_dir;
        for domain in created_keys {
            let _ = crate::apply::keys::delete_key_folder(keys_dir, domain);
        }
        // The pending deletions never happened (the
        // commit did not happen): remove the file.
        let _ = fs::remove_file(
            self.volume_root
                .join(crate::apply::delete::PENDING_FILE_NAME),
        );
        let previous_dir = self.volume_root.join("previous");
        // Restore the snapshot files (best effort:
        // every step runs even if some fail).
        let mut rollback_failures: Vec<(String, String)> = Vec::new();
        for file in &old_set.files {
            let src = previous_dir.join(&file.path);
            match fs::read(&src) {
                Ok(content) => {
                    let dst = self.volume_root.join(&file.path);
                    if let Some(parent) = dst.parent() {
                        if let Err(e) = fs::create_dir_all(parent) {
                            rollback_failures
                                .push((format!("restore:{}", file.path), format!("{e:?}")));
                            continue;
                        }
                    }
                    if let Err(e) = fs::write(&dst, &content) {
                        rollback_failures
                            .push((format!("restore:{}", file.path), format!("{e:?}")));
                    }
                }
                Err(e) => {
                    rollback_failures.push((format!("restore:{}", file.path), format!("{e:?}")));
                }
            }
        }
        // Remove the rendered files that the old state does
        // not have. Only the render's own folders
        // (`generated/` and `dns-output/`) are walked: the
        // rest of the config volume (the state files, the
        // pending-deletions list, the previous snapshot) is
        // not the render's to remove.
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
        // Reload the services in the reverse order of
        // the plan (best effort).
        let plan = build_plan(change_set);
        for step in plan.steps.iter().rev() {
            if let Action::Reload(service) = step.action {
                if service == crate::docker::service::Service::Mta {
                    let outcome = match run_command_with_timeout(
                        control,
                        service,
                        KnownCommand::Reload,
                        &[],
                        KnownCommand::Reload.timeout(),
                    )
                    .await
                    {
                        Ok(Ok(_)) => None,
                        Ok(Err(e)) => Some(e),
                        Err(_) => Some(ControlError::Timeout),
                    };
                    if let Some(e) = outcome {
                        rollback_failures.push((step.name.clone(), format!("{e:?}")));
                    }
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
            // The rollback itself failed: set the
            // persistent inconsistent marker and
            // report the "rollback failed" result.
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
    async fn check_resources<C: DockerControl>(&self, control: &mut C) -> Result<(), String> {
        for service in [
            crate::docker::service::Service::Mta,
            crate::docker::service::Service::Imap,
            crate::docker::service::Service::Dkim,
        ] {
            match control.inspect(service).await {
                Ok(info) if info.running => {}
                Ok(_) => return Err(format!("service {} is not running", service.name())),
                Err(e) => return Err(format!("service {}: {}", service.name(), e)),
            }
        }
        Ok(())
    }
}

/// The texthash map spec of a staged file as the containers
/// see it: the config volume is mounted at /config.
fn texthash_map_spec(staging_rel: &str, file_path: &str) -> String {
    format!("texthash:/config/{staging_rel}/{file_path}")
}

/// The files that are Postfix key/value texthash
/// tables (the list-style tables are not queried by
/// `postmap -q`).
pub(crate) fn is_texthash_file(path: &str) -> bool {
    // Only the key/value tables can be checked by looking
    // up each key (postmap -q <key> <map>). The list
    // style tables (relay_domains, relay_recipients) have
    // bare lines without a lookup value.
    matches!(
        path,
        "generated/postfix/virtual_mailboxes"
            | "generated/postfix/recipient_bcc"
            | "generated/postfix/sender_login"
            | "generated/postfix/transport"
    )
}

/// Pre-check (ticket E4-07, step 4): for every texthash table
/// of the staged set, look up each of its keys through the
/// mail server's own lookup tool (KnownCommand::QueryTable).
/// (ticket E4-07, step 10): a step that times out is a
/// failed step (ControlError::Timeout).
async fn run_command_with_timeout<C: DockerControl>(
    control: &mut C,
    service: Service,
    command: KnownCommand,
    validated_args: &[String],
    timeout: Duration,
) -> Result<Result<crate::docker::error::CommandOutput, ControlError>, ControlError> {
    let fut = control.run_command(service, command, validated_args, None);
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(result)) => Ok(Ok(result)),
        Ok(Err(e)) => Ok(Err(e)),
        Err(_) => Err(ControlError::Timeout),
    }
}

async fn precheck<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
    old: &StateSet,
    staging_rel: &str,
) -> Result<(), String> {
    for file in &new_set.files {
        if !is_texthash_file(&file.path) {
            continue;
        }
        for line in file.content.lines() {
            // A table line is "<key> <value>"; the lookup
            // key is the first token (a line without a
            // value is its own key).
            let key = line.split_whitespace().next().unwrap_or("");
            if key.is_empty() || key.starts_with('#') {
                continue;
            }
            let command = KnownCommand::QueryTable {
                key: key.to_string(),
                file: texthash_map_spec(staging_rel, &file.path),
            };
            let timeout = command.timeout();
            let output = match run_command_with_timeout(
                control,
                Service::Mta,
                command,
                &[key.to_string()],
                timeout,
            )
            .await
            {
                Ok(Ok(output)) => output,
                Ok(Err(e)) => {
                    return Err(format!("lookup of {key} in {} failed: {e:?}", file.path));
                }
                Err(_) => {
                    return Err(format!("lookup of {key} in {} timed out", file.path));
                }
            };
            if output.exit_code != 0 {
                return Err(format!(
                    "lookup of {key} in {} failed (exit code {})",
                    file.path, output.exit_code
                ));
            }
        }
    }
    // Dovecot users: every mailbox of the old state must
    // exist in the live dovecot (looked up through the
    // imap service's own lookup tool). The users of the
    // new state are checked after the swap (the staged
    // users file is moved into place by the swap).
    for domain in &old.mail.domains {
        for mailbox in &domain.mailboxes {
            let user = format!("{}@{}", mailbox.local_part, domain.domain);
            let command = KnownCommand::LookUpUser { user: user.clone() };
            let timeout = command.timeout();
            let output =
                match run_command_with_timeout(control, Service::Imap, command, &[], timeout).await
                {
                    Ok(Ok(output)) => output,
                    Ok(Err(e)) => {
                        return Err(format!("look up user {user} failed: {e:?}"));
                    }
                    Err(_) => {
                        return Err(format!("look up user {user} timed out"));
                    }
                };
            if output.exit_code != 0 {
                return Err(format!(
                    "look up user {user} failed (exit code {})",
                    output.exit_code
                ));
            }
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

fn write_file(dir: &Path, relative: &str, content: &str, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, content)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn copy_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst).map(|_| ())
}

fn walk_files(root: &Path) -> Vec<PathBuf> {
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
        // Fail at the first reload (no verify outputs are
        // scripted, so the apply fails no later than verify).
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
            ApplyResult::FailedAndRollbackFailed { failing_step, .. } => {
                assert_eq!(failing_step, "precheck");
            }
            other => panic!("expected FailedAndRollbackFailed, got {other:?}"),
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
            .position(|c| matches!(&c.command, KnownCommand::LookUpUser { .. }))
            .expect("a LookUpUser call must happen");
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
            ApplyResult::FailedAndRollbackFailed { failing_step, .. } => {
                assert_eq!(failing_step, "precheck");
            }
            other => panic!("expected FailedAndRollbackFailed, got {other:?}"),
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
            // failed apply (by design).
            if relative.starts_with("settings.toml")
                || relative.starts_with("mail.toml")
                || relative.starts_with("previous/")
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
                old.clone(),
                &old_set,
                &render::render_set(&new.settings, &new.mail, &[]),
                &change_set,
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
                domain: "client.test".to_string(),
                local_part: "bob".to_string(),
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
