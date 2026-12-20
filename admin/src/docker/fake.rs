// Fake control layer (Epic 4, ticket E4-05, part C).
//
// The fake is an in-memory version of the interface. It records
// every call (service, command, arguments, whether standard input
// was given, but not the content of secrets), returns scripted
// results, and can inject a failure at the Nth call, at the first
// call of a named command, or after a named step.

use std::collections::HashMap;

use crate::docker::error::CommandOutput;
use crate::docker::interface::{DockerControl, ServiceInfo};
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;

/// A recorded call (ticket E4-05, step 11: the record holds the
/// service, the command, the arguments and whether standard input
/// was given; never the content of secrets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    /// The service.
    pub service: Service,
    /// The known command.
    pub command: KnownCommand,
    /// The arguments that were passed to the command.
    pub args: Vec<String>,
    /// Whether standard input was given for the command.
    pub stdin_given: bool,
}

/// One scripted result for a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptedOutcome {
    /// A success with the given exit code and output.
    Ok {
        exit_code: i32,
        stdout: String,
        stderr: String,
    },
    /// A failure with the given control error.
    Err(crate::docker::error::ControlError),
    /// A timeout: the command may still be running.
    Timeout,
}

/// A pattern for a scripted outcome: match a control
/// call by its command and, where the command has
/// several validated values, by one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptMatch {
    /// The CheckConfig command (postconf -n, mta).
    CheckConfig,
    /// The ListDkimDomains command (dkim-list, dkim).
    ListDkimDomains,
    /// A QueryTable command (postmap -q) for the given key
    /// and map file.
    QueryTable { key: String, file: String },
    /// A LookUpUser command (doveadm user) for the given user.
    LookUpUser { user: String },
    /// The ListMailboxes command (list-mailboxes, imap).
    ListMailboxes,
    /// The RunKeyGenerator command (dkim-gen, dkim) for any domain.
    RunKeyGenerator,
}

/// Whether a control call matches the pattern.
fn script_match_hits(
    m: &ScriptMatch,
    service: Service,
    command: &KnownCommand,
    _args: &[String],
) -> bool {
    match m {
        ScriptMatch::CheckConfig => matches!(command, KnownCommand::CheckConfig),
        ScriptMatch::ListDkimDomains => matches!(command, KnownCommand::ListDkimDomains),
        ScriptMatch::ListMailboxes => matches!(command, KnownCommand::ListMailboxes),
        ScriptMatch::RunKeyGenerator => matches!(command, KnownCommand::RunKeyGenerator { .. }),
        ScriptMatch::QueryTable { key, file } => match command {
            KnownCommand::QueryTable { key: k, file: f } => {
                k == key && f == file && service == Service::Mta
            }
            _ => false,
        },
        ScriptMatch::LookUpUser { user } => match command {
            KnownCommand::LookUpUser { user: u, .. } => u == user && service == Service::Imap,
            _ => false,
        },
    }
}

/// Convert a scripted outcome into the command result.
fn scripted_outcome_to_result(
    o: &ScriptedOutcome,
) -> Result<CommandOutput, crate::docker::error::ControlError> {
    match o {
        ScriptedOutcome::Ok {
            exit_code,
            stdout,
            stderr,
        } => Ok(CommandOutput {
            exit_code: *exit_code,
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            output_cut: false,
        }),
        ScriptedOutcome::Err(err) => Err(err.clone()),
        ScriptedOutcome::Timeout => Err(crate::docker::error::ControlError::Timeout),
    }
}

/// A simulated live system (ticket E4-08): the fake answers the
/// lookup commands of the verification from it, the way the real
/// services answer from their loaded files. A test breaks one answer
/// by changing the model (a missing user, a wrong value, an extra
/// signing domain, a password that no longer logs in).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FakeLive {
    /// The tables, by map spec (`texthash:/config/...`): key to value.
    pub tables: HashMap<String, std::collections::BTreeMap<String, String>>,
    /// The users the mailbox server knows: name to home.
    pub users: std::collections::BTreeMap<String, String>,
    /// Extra passwords that log in: user to password (a test's break).
    pub passwords: std::collections::BTreeMap<String, String>,
    /// The password hashes of the user file: a login works when the
    /// password matches the hash, as in Dovecot.
    pub hashes: std::collections::BTreeMap<String, String>,
    /// The domains the signer loaded.
    pub dkim_domains: std::collections::BTreeSet<String>,
    /// The Postfix settings applied at the last reload (apply-settings).
    pub postfix_settings: std::collections::BTreeMap<String, String>,
}

impl FakeLive {
    /// The live system that has loaded the rendered set: its tables,
    /// its users, and its signing domains; `passwords` are the logins
    /// that work.
    pub fn loaded(set: &crate::render::RenderedSet, passwords: &[(&str, &str)]) -> Self {
        let mut live = FakeLive::default();
        for file in &set.files {
            if crate::apply::exec::pipeline::is_texthash_file(&file.path) {
                live.tables.insert(
                    format!("texthash:/config/{}", file.path),
                    crate::apply::verify::table_entries(&file.content)
                        .into_iter()
                        .collect(),
                );
            }
        }
        live.users = crate::apply::verify::user_homes(set);
        live.hashes = crate::apply::verify::user_hashes(set);
        live.passwords = passwords
            .iter()
            .map(|(u, p)| (u.to_string(), p.to_string()))
            .collect();
        live.dkim_domains = crate::apply::verify::signing_domains(set)
            .into_iter()
            .collect();
        live.postfix_settings = crate::apply::verify::postfix_settings(set)
            .into_iter()
            .collect();
        live
    }

    /// The live files of a config volume (its `generated/` folder), as a
    /// rendered set.
    fn volume_set(root: &std::path::Path) -> crate::render::RenderedSet {
        let mut set = crate::render::RenderedSet::new();
        let mut pending = vec![root.join("generated")];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if let (Ok(relative), Ok(content)) =
                    (path.strip_prefix(root), std::fs::read_to_string(&path))
                {
                    let relative = relative.to_string_lossy().replace('\\', "/");
                    set.add(&relative, &content, "", false);
                }
            }
        }
        set
    }

    /// The answer of the live system to a command, if the model covers it.
    fn answer(&self, command: &KnownCommand, stdin: Option<&str>) -> Option<CommandOutput> {
        let out = |exit_code: i32, stdout: String, stderr: String| CommandOutput {
            exit_code,
            stdout,
            stderr,
            output_cut: false,
        };
        match command {
            KnownCommand::CheckConfig => Some(out(0, String::new(), String::new())),
            KnownCommand::ListDkimDomains => {
                let domains: Vec<&str> = self.dkim_domains.iter().map(String::as_str).collect();
                Some(out(0, domains.join("\n"), String::new()))
            }
            KnownCommand::QueryTableBatch { file } => {
                let table = self.tables.get(file).cloned().unwrap_or_default();
                let mut stdout = String::new();
                for key in stdin.unwrap_or("").lines() {
                    if let Some(value) = table.get(key) {
                        stdout.push_str(&format!("{key}\t{value}\n"));
                    }
                }
                // postmap -q - exits 1 when no key was found.
                let code = if stdout.is_empty() { 1 } else { 0 };
                Some(out(code, stdout, String::new()))
            }
            // Only the live tables are modeled; a lookup in another file
            // (the pre-check reads the staged files) is left to the script.
            KnownCommand::QueryTable { key, file } => {
                self.tables.get(file).map(|t| match t.get(key) {
                    Some(value) => out(0, format!("{value}\n"), String::new()),
                    None => out(1, String::new(), String::new()),
                })
            }
            KnownCommand::LookUpUserHomes { users } => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                for user in users {
                    match self.users.get(user) {
                        Some(home) => stdout.push_str(&format!("{home}\n\n")),
                        None => stderr
                            .push_str(&format!("\nuserdb lookup: user {user} doesn't exist\n")),
                    }
                }
                // doveadm exits 67 when a user does not exist.
                let code = if stderr.is_empty() { 0 } else { 67 };
                Some(out(code, stdout, stderr))
            }
            KnownCommand::PrintSetting { setting }
            | KnownCommand::PrintServiceSetting { setting } => {
                Some(match self.postfix_settings.get(setting) {
                    Some(value) => out(0, format!("{setting} = {value}\n"), String::new()),
                    None => out(0, String::new(), String::new()),
                })
            }
            KnownCommand::TestAuth { user } => {
                let password = stdin.unwrap_or("");
                let ok = self.passwords.get(user).map(String::as_str) == Some(password)
                    || self.hashes.get(user).is_some_and(|hash| {
                        !hash.is_empty() && crate::secrets::verify_mailbox_password(password, hash)
                    });
                // doveadm auth test exits 77 when the login fails.
                Some(out(if ok { 0 } else { 77 }, String::new(), String::new()))
            }
            _ => None,
        }
    }
}

/// The current time in seconds since the epoch.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The part of the live system a service loads again.
#[derive(Debug, Clone, Copy)]
enum Reload {
    Settings,
    Users,
    SigningDomains,
}

/// A failure injection rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureInjection {
    /// Fail at the Nth call (0-based).
    AtCall(usize),
    /// Fail at the first call of a named command.
    FirstOfCommand(KnownCommand),
}

/// The state of a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Running,
    Unhealthy,
    Restarting,
}

/// The fake control layer (ticket E4-05, part C).
pub struct FakeDockerControl {
    /// Every call, in order.
    pub calls: Vec<CallRecord>,
    /// The scripted outcomes, one per call (the calls are matched
    /// in order; a call with no scripted outcome gets a success).
    pub script: Vec<ScriptedOutcome>,
    /// Pattern-scripted outcomes (matched in order; the
    /// first matching pattern wins).
    pub script_by_call: Vec<(ScriptMatch, ScriptedOutcome)>,
    /// The failure injection, if any.
    pub failure_injection: Option<FailureInjection>,
    /// The service states.
    pub service_states: HashMap<Service, ServiceState>,
    /// The simulated live system, if the test uses one: it answers the
    /// lookup commands that no pattern script matched.
    pub live: Option<FakeLive>,
    /// The times of the mail server reloads (seconds since the epoch): each
    /// leaves a `reload` line in the mail server's log.
    pub mta_reloads: Vec<i64>,
    /// The config volume the live system reads, if the test uses one:
    /// the mail server loads its tables from it at a reload, the signer
    /// its domains at a restart, and the mailbox server reads its user
    /// file at every lookup (as the real services do).
    pub live_volume: Option<std::path::PathBuf>,
}

impl FakeDockerControl {
    /// Create an empty fake.
    pub fn new() -> Self {
        Self {
            calls: Vec::new(),
            script: Vec::new(),
            script_by_call: Vec::new(),
            failure_injection: None,
            service_states: HashMap::new(),
            live: None,
            live_volume: None,
            mta_reloads: Vec::new(),
        }
    }

    /// Make the live system read the given config volume: it starts
    /// with the files there loaded.
    pub fn use_live_volume(&mut self, root: &std::path::Path) {
        self.live = Some(FakeLive::loaded(&FakeLive::volume_set(root), &[]));
        self.live_volume = Some(root.to_path_buf());
    }

    /// The answer of `postmap -q` in volume mode: it reads the table file
    /// at the time of the call (a missing file is a fatal error).
    fn answer_from_disk(
        &self,
        command: &KnownCommand,
        stdin: Option<&str>,
    ) -> Option<CommandOutput> {
        let root = self.live_volume.as_ref()?;
        let file = match command {
            KnownCommand::QueryTableBatch { file } | KnownCommand::QueryTable { file, .. } => file,
            _ => return None,
        };
        let relative = file.strip_prefix("texthash:/config/")?;
        let Ok(content) = std::fs::read_to_string(root.join(relative)) else {
            return Some(CommandOutput {
                exit_code: 1,
                stdout: String::new(),
                stderr: format!(
                    "postmap: fatal: open {relative}: No such file or directory
"
                ),
                output_cut: false,
            });
        };
        let mut disk = FakeLive::default();
        disk.tables.insert(
            file.clone(),
            crate::apply::verify::table_entries(&content)
                .into_iter()
                .collect(),
        );
        disk.answer(command, stdin)
    }

    /// Load part of the live system again from the volume.
    fn reload_live(&mut self, what: Reload) {
        let (Some(root), Some(live)) = (self.live_volume.as_ref(), self.live.as_mut()) else {
            return;
        };
        let fresh = FakeLive::loaded(&FakeLive::volume_set(root), &[]);
        match what {
            Reload::Users => {
                live.users = fresh.users;
                live.hashes = fresh.hashes;
            }
            Reload::SigningDomains => live.dkim_domains = fresh.dkim_domains,
            Reload::Settings => live.postfix_settings = fresh.postfix_settings,
        }
    }

    /// Set the state of a service (running, unhealthy, restarting).
    pub fn set_service_state(&mut self, service: Service, state: ServiceState) {
        self.service_states.insert(service, state);
    }

    /// Set a failure injection (fail at the Nth call, or at the
    /// first call of a named command).
    pub fn set_failure_injection(&mut self, injection: FailureInjection) {
        self.failure_injection = Some(injection);
    }

    /// Add a pattern-scripted outcome (matched on the
    /// call's command and validated values).
    pub fn push_script_match(&mut self, m: ScriptMatch, o: ScriptedOutcome) {
        self.script_by_call.push((m, o));
    }

    /// The number of recorded calls.
    pub fn call_count(&self) -> usize {
        self.calls.len()
    }
}

impl Default for FakeDockerControl {
    fn default() -> Self {
        Self::new()
    }
}

/// The fake implements the interface (ticket E4-05, part C).
impl DockerControl for FakeDockerControl {
    async fn run_command(
        &mut self,
        service: Service,
        command: KnownCommand,
        validated_args: &[String],
        stdin: Option<String>,
    ) -> Result<CommandOutput, crate::docker::error::ControlError> {
        use crate::docker::error::ControlError;
        // The service must allow run commands and the command must
        // belong to that service.
        if !service.allows_run_command() || command.service() != service {
            return Err(ControlError::ServiceDisallowsOperation);
        }
        // Record the call.
        let stdin_given = command.uses_stdin();
        let args = command.args(validated_args);
        self.calls.push(CallRecord {
            service,
            command: command.clone(),
            args: args.clone(),
            stdin_given,
        });

        // Failure injection.
        if let Some(injection) = &self.failure_injection {
            match injection {
                FailureInjection::AtCall(n) => {
                    if self.calls.len() - 1 == *n {
                        return Err(crate::docker::error::ControlError::CommandNotFound);
                    }
                }
                FailureInjection::FirstOfCommand(cmd) => {
                    // Only the first call of the command fails (a rollback
                    // that runs it again then succeeds).
                    let calls_of_it = self.calls.iter().filter(|c| c.command == *cmd).count();
                    if calls_of_it == 1 {
                        return Err(crate::docker::error::ControlError::CommandNotFound);
                    }
                }
            }
        }

        // Pattern-scripted outcome: the first matching
        // pattern wins.
        if let Some((_, o)) = self
            .script_by_call
            .iter()
            .find(|(m, _)| script_match_hits(m, service, &command, &args))
        {
            return scripted_outcome_to_result(o);
        }
        // The real services load their files at these points.
        match &command {
            // postmap -q reads the table files on disk, not what the
            // running mail server loaded; a reload leaves its line in the
            // log, which is the evidence the verification looks for.
            KnownCommand::Reload if service == Service::Mta => {
                self.mta_reloads.push(unix_now());
                // apply-settings applies the rendered settings first.
                self.reload_live(Reload::Settings);
            }
            KnownCommand::LookUpUserHomes { .. } | KnownCommand::TestAuth { .. } => {
                self.reload_live(Reload::Users)
            }
            _ => {}
        }
        // A table lookup in volume mode reads the file on disk.
        if let Some(answer) = self.answer_from_disk(&command, stdin.as_deref()) {
            return Ok(answer);
        }
        // The simulated live system.
        if let Some(answer) = self
            .live
            .as_ref()
            .and_then(|live| live.answer(&command, stdin.as_deref()))
        {
            return Ok(answer);
        }
        // Scripted outcome for this call.
        let index = self.calls.len() - 1;
        if index < self.script.len() {
            return scripted_outcome_to_result(&self.script[index]);
        }
        // The delete-mailbox helper reports each mailbox it handled.
        let mut stdout = String::new();
        if let KnownCommand::DeleteMailbox { pairs } = &command {
            for (d, l) in pairs {
                stdout.push_str(&format!("deleted {d} {l}\n"));
            }
        }
        // Default: success.
        Ok(CommandOutput {
            exit_code: 0,
            stdout,
            stderr: String::new(),
            output_cut: false,
        })
    }

    async fn restart(
        &mut self,
        service: Service,
        wait_healthy: bool,
        _timeout: std::time::Duration,
    ) -> Result<(), crate::docker::error::ControlError> {
        use crate::docker::error::ControlError;
        if !service.allows_restart() {
            return Err(ControlError::ServiceDisallowsOperation);
        }
        if let Some(state) = self.service_states.get(&service) {
            if !matches!(state, ServiceState::Running) {
                return Err(ControlError::ContainerNotRunning);
            }
        }
        // A restart without the wait leaves the state at
        // Restarting; a restart that waits for health returns
        // with the service running again (the fake does not
        // model the time).
        if !wait_healthy {
            if let Some(state) = self.service_states.get_mut(&service) {
                *state = ServiceState::Restarting;
            }
        }
        // The signer reads its tables at start-up only.
        if service == Service::Dkim {
            self.reload_live(Reload::SigningDomains);
        }
        Ok(())
    }

    async fn inspect(
        &mut self,
        service: Service,
    ) -> Result<ServiceInfo, crate::docker::error::ControlError> {
        use crate::docker::error::ControlError;
        if !service.allows_inspect() {
            return Err(ControlError::ServiceDisallowsOperation);
        }
        let (running, healthy) = match self.service_states.get(&service) {
            Some(ServiceState::Restarting) => (true, false),
            Some(ServiceState::Unhealthy) => (true, false),
            Some(ServiceState::Running) | None => (true, true),
        };
        Ok(ServiceInfo {
            service,
            running,
            healthy,
            image: None,
            labels: std::collections::BTreeMap::new(),
            restart_count: 0,
            started_at: None,
        })
    }

    async fn read_logs(
        &mut self,
        service: Service,
        max_lines: usize,
    ) -> Result<String, crate::docker::error::ControlError> {
        use crate::docker::error::ControlError;
        if !service.allows_read_logs() {
            return Err(ControlError::ServiceDisallowsOperation);
        }
        // The fake has no logs; return a summary line per recorded
        // call (for the tests).
        let mut lines: Vec<String> = self
            .calls
            .iter()
            .rev()
            .take(max_lines)
            .map(|call| format!("{} {:?}", call.service.name(), call.args))
            .collect();
        lines.reverse();
        Ok(lines.join("\n") + if lines.is_empty() { "" } else { "\n" })
    }

    async fn read_logs_since(
        &mut self,
        service: Service,
        since: i64,
    ) -> Result<String, crate::docker::error::ControlError> {
        if service != Service::Mta {
            return self.read_logs(service, 10_000).await;
        }
        // The mail server's reload lines, as Postfix writes them.
        Ok(self
            .mta_reloads
            .iter()
            .filter(|t| **t >= since)
            .map(|_| "postfix/master[1]: reload -- version 3.10.13, configuration /etc/postfix\n")
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::interface::DockerControl;

    #[tokio::test]
    async fn fake_records_calls() {
        let mut fake = FakeDockerControl::new();
        let command = KnownCommand::CheckConfig;
        let args = command.args(&[]);
        let output = fake
            .run_command(Service::Mta, command.clone(), &args, None)
            .await
            .expect("command ok");
        assert_eq!(output.exit_code, 0);
        assert_eq!(fake.call_count(), 1);
        assert_eq!(fake.calls.len(), 1);
        assert_eq!(fake.calls[0].command, command);
        assert!(!fake.calls[0].stdin_given);
    }

    #[tokio::test]
    async fn fake_returns_scripted_output() {
        let mut fake = FakeDockerControl::new();
        fake.script.push(ScriptedOutcome::Ok {
            exit_code: 0,
            stdout: "hello".to_string(),
            stderr: String::new(),
        });
        let command = KnownCommand::ListQueue;
        let args = command.args(&[]);
        let output = fake
            .run_command(Service::Mta, command.clone(), &args, None)
            .await
            .expect("ok");
        assert_eq!(output.stdout, "hello");
    }

    #[tokio::test]
    async fn fake_failure_injection_at_call() {
        let mut fake = FakeDockerControl::new();
        fake.set_failure_injection(FailureInjection::AtCall(0));
        let command = KnownCommand::CheckConfig;
        let args = command.args(&[]);
        let result = fake
            .run_command(Service::Mta, command.clone(), &args, None)
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn fake_failure_injection_first_of_command() {
        let mut fake = FakeDockerControl::new();
        fake.set_failure_injection(FailureInjection::FirstOfCommand(KnownCommand::ListQueue));
        let command = KnownCommand::ListQueue;
        let args = command.args(&[]);
        // A different command first: must succeed.
        let other = KnownCommand::CheckConfig;
        let other_args = other.args(&[]);
        let output = fake
            .run_command(Service::Mta, other.clone(), &other_args, None)
            .await
            .expect("other command ok");
        assert_eq!(output.exit_code, 0);
        // The first call of ListQueue must fail.
        let result = fake
            .run_command(Service::Mta, command.clone(), &args, None)
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn fake_rejects_webmail_command() {
        let mut fake = FakeDockerControl::new();
        let command = KnownCommand::CheckConfig; // mta command
        let result = fake
            .run_command(Service::Webmail, command.clone(), &[], None)
            .await;
        assert!(result.is_err());
    }
}
