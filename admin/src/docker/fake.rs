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
        _stdin: Option<String>,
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
                    if matches!(&self.calls.last(), Some(call) if call.command == *cmd) {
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
        // Scripted outcome for this call.
        let index = self.calls.len() - 1;
        if index < self.script.len() {
            return scripted_outcome_to_result(&self.script[index]);
        }
        // Default: success with no output.
        Ok(CommandOutput {
            exit_code: 0,
            stdout: String::new(),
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
