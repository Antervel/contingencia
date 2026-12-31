// Real Docker control layer (Epic 4, ticket E4-05, part B).
//
// Implements the DockerControl trait with the bollard client. Containers
// are found by the Compose labels of the appliance's own project (never
// by a fixed container name; ticket E5-06: see `pick_container`). Commands are execs with an argument list (no shell), output
// is capped at the command's maximum output size, the timeout is
// enforced by cancelling the wait, and the exit code is read from
// the exec inspect after the output ends.

use crate::docker::error::{CommandOutput, ControlError};
use crate::docker::interface::{DockerControl, ServiceInfo};
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use bollard::container::{
    InspectContainerOptions, ListContainersOptions, LogsOptions, RestartContainerOptions,
};
use bollard::exec::{CreateExecOptions, StartExecOptions};
use bollard::models::{ContainerInspectResponse, ExecInspectResponse};
use bollard::{models::HealthStatusEnum, Docker};
use futures_util::TryStreamExt;

/// How long to wait for a service container to become running
/// during the startup check, and how often to poll.
const CHECK_SERVICE_WAIT_SECS: u64 = 10;
const CHECK_SERVICE_POLL_MS: u64 = 500;

/// How often to poll the health of a restarted service.
const RESTART_POLL_MS: u64 = 500;

pub struct RealDockerControl {
    client: Docker,
    /// The Compose project of the appliance (CONTINGENCY_PROJECT); empty
    /// in the tests, where any project matches.
    project: String,
}

/// How many times to try to reach the Docker socket before giving
/// up, and how long to wait between attempts.
const MAX_CONNECT_ATTEMPTS: usize = 3;
const CONNECT_RETRY_DELAY_MS: u64 = 500;

impl RealDockerControl {
    /// Connect to the Docker socket, retrying a few times on a
    /// failed connection (ticket E4-05, step 9: only connection
    /// failures are retried, never a command that may have run).
    pub async fn connect() -> Result<Self, ControlError> {
        let mut attempts = 0;
        loop {
            let client =
                Docker::connect_with_socket_defaults().map_err(|_| ControlError::SocketMissing)?;
            match client.ping().await {
                Ok(_) => {
                    return Ok(Self {
                        client,
                        project: std::env::var("CONTINGENCY_PROJECT").unwrap_or_default(),
                    })
                }
                Err(_) => {
                    attempts += 1;
                    if attempts >= MAX_CONNECT_ATTEMPTS {
                        return Err(ControlError::SocketMissing);
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(CONNECT_RETRY_DELAY_MS))
                        .await;
                }
            }
        }
    }

    /// Whether the Docker socket is reachable (used by tests to
    /// skip when the prototype stack is not available).
    pub async fn connected(&self) -> bool {
        self.client.ping().await.is_ok()
    }

    async fn find_container_id(&self, service: Service) -> Result<String, ControlError> {
        let containers = self
            .client
            .list_containers(Some(ListContainersOptions::<String> {
                all: true,
                limit: None,
                size: false,
                filters: Default::default(),
            }))
            .await
            .map_err(map_bollard_error)?;
        pick_container(&containers, service.name(), &self.project)
            .ok_or(ControlError::ContainerNotFound)
    }

    async fn inspect_service(&self, service: Service) -> Result<ServiceInfo, ControlError> {
        let container_id = self.find_container_id(service).await?;
        let inspect: ContainerInspectResponse = self
            .client
            .inspect_container(&container_id, Some(InspectContainerOptions { size: false }))
            .await
            .map_err(map_bollard_error)?;
        let running = container_running(&inspect);
        let healthy = inspect
            .state
            .as_ref()
            .and_then(|s| s.health.as_ref())
            .and_then(|h| h.status)
            .is_some_and(|s| matches!(s, HealthStatusEnum::HEALTHY));
        let labels = inspect
            .config
            .as_ref()
            .and_then(|c| c.labels.clone())
            .unwrap_or_default()
            .into_iter()
            .collect();
        let image = inspect
            .image
            .or_else(|| inspect.config.as_ref().and_then(|c| c.image.clone()));
        let restart_count = inspect.restart_count.unwrap_or(0);
        let started_at = inspect
            .state
            .as_ref()
            .and_then(|s| s.started_at.clone())
            .or(inspect.created);
        Ok(ServiceInfo {
            service,
            running,
            healthy,
            image,
            labels,
            restart_count: restart_count as u64,
            started_at,
        })
    }

    /// Check that the Docker socket answers and that every required
    /// service container exists and is running (the services may
    /// still be starting; this waits up to a limit). Returns the
    /// list of problems (empty when everything is fine).
    pub async fn check_all_services(&self) -> Vec<String> {
        let mut problems: Vec<String> = Vec::new();
        if !self.connected().await {
            problems.push("docker socket does not answer".to_string());
            return problems;
        }
        for service in [
            Service::Mta,
            Service::Imap,
            Service::Dkim,
            Service::Webmail,
            Service::Admin,
        ] {
            let container_id = match self.find_container_id(service).await {
                Ok(id) => id,
                Err(ControlError::ContainerNotFound) => {
                    problems.push(format!("service {} container not found", service.name()));
                    continue;
                }
                Err(e) => {
                    problems.push(format!("service {}: {}", service.name(), e));
                    continue;
                }
            };
            // Wait (up to a limit) for the container to be running.
            let deadline = tokio::time::Instant::now()
                + std::time::Duration::from_secs(CHECK_SERVICE_WAIT_SECS);
            loop {
                let inspect: ContainerInspectResponse = match self
                    .client
                    .inspect_container(&container_id, Some(InspectContainerOptions { size: false }))
                    .await
                {
                    Ok(inspect) => inspect,
                    Err(_) => {
                        problems.push(format!("service {} could not be inspected", service.name()));
                        break;
                    }
                };
                if container_running(&inspect) {
                    break;
                }
                if tokio::time::Instant::now() >= deadline {
                    problems.push(format!("service {} is not running", service.name()));
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(CHECK_SERVICE_POLL_MS)).await;
            }
        }
        problems
    }

    async fn run_command_inner(
        &mut self,
        service: Service,
        command: KnownCommand,
        validated_args: &[String],
        stdin: Option<String>,
    ) -> Result<CommandOutput, crate::docker::error::ControlError> {
        let container_id = self.find_container_id(service).await?;
        let args = command.args(validated_args);
        let create_opts = CreateExecOptions {
            cmd: Some(args),
            attach_stdout: Some(true),
            attach_stderr: Some(true),
            attach_stdin: Some(command.uses_stdin()),
            tty: Some(false),
            detach_keys: None,
            env: None,
            privileged: None,
            user: None,
            working_dir: None,
        };
        let create = self
            .client
            .create_exec(&container_id, create_opts)
            .await
            .map_err(map_bollard_error)?;
        let start = self
            .client
            .start_exec(
                &create.id,
                Some(StartExecOptions {
                    detach: false,
                    tty: false,
                    output_capacity: Some(command.max_output()),
                }),
            )
            .await
            .map_err(map_bollard_error)?;
        let (output, input) = match start {
            bollard::exec::StartExecResults::Attached { output, input } => (output, Some(input)),
            bollard::exec::StartExecResults::Detached => {
                return Err(crate::docker::error::ControlError::CommandNotFound);
            }
        };
        // Give standard input to the command if it needs one
        // (and close it afterwards), while reading the output
        // until the command ends: a batched lookup writes
        // its answers while its keys are still arriving, so
        // writing all the input first could fill both pipes.
        let write_input = async {
            if command.uses_stdin() {
                if let (Some(mut input), Some(value)) = (input, stdin) {
                    use tokio::io::AsyncWriteExt;
                    let _ = input.write_all(value.as_bytes()).await;
                    let _ = input.shutdown().await;
                }
            }
        };
        let read_output = output.try_collect::<Vec<bollard::container::LogOutput>>();
        let ((), items) = tokio::join!(write_input, read_output);
        let items = items.map_err(map_bollard_error)?;
        let mut stdout = String::new();
        let mut stderr = String::new();
        let mut output_cut = false;
        for item in items {
            match item {
                bollard::container::LogOutput::StdOut { message } => {
                    stdout.push_str(&String::from_utf8_lossy(&message));
                }
                bollard::container::LogOutput::StdErr { message } => {
                    stderr.push_str(&String::from_utf8_lossy(&message));
                }
                bollard::container::LogOutput::StdIn { .. }
                | bollard::container::LogOutput::Console { .. } => {}
            }
        }
        // Cap the output: if the total size exceeds the cap, cut it
        // and report that it was cut.
        let cap = command.max_output();
        let total = stdout.len() + stderr.len();
        if total > cap {
            output_cut = true;
            let stdout_bytes = stdout.as_bytes();
            let stderr_bytes = stderr.as_bytes();
            // Keep at most cap bytes in total: drop from the end of
            // the combined output.
            let mut kept = 0usize;
            for _b in stdout_bytes {
                if kept >= cap {
                    break;
                }
                kept += 1;
            }
            stdout.truncate(kept.min(stdout.len()));
            let mut kept2 = 0usize;
            for _b in stderr_bytes {
                if kept + kept2 >= cap {
                    break;
                }
                kept2 += 1;
            }
            stderr.truncate(kept2.min(stderr.len()));
        }
        // Read the exit code after the output ends.
        let inspect: ExecInspectResponse = self
            .client
            .inspect_exec(&create.id)
            .await
            .map_err(map_bollard_error)?;
        let exit_code = inspect.exit_code.unwrap_or(0) as i32;
        Ok(CommandOutput {
            exit_code,
            stdout,
            stderr,
            output_cut,
        })
    }
}

fn map_bollard_error(e: bollard::errors::Error) -> ControlError {
    // The daemon's own words, for the operator (they hold no secret: a
    // status code and a message about a container or an exec).
    tracing::warn!(error = %e, "a Docker call failed");
    ControlError::DaemonRefused
}

/// The container of a service of the appliance, from a container list.
///
/// A service container has the labels Compose gives it at `up`: the
/// project, the service, and `com.docker.compose.oneoff=False`. The
/// first two are not enough (ticket E5-06): an image built by Compose
/// carries the project and service labels, so every container made from
/// it by hand (the backup helper, a `docker run` of the image) inherits
/// them, and a container of another project can have the same service
/// name. Such a container was taken for the service, and the commands
/// of an apply ran in it and failed. So the project must match (when
/// known), the container must not be a one-off, and a running container
/// is preferred to a stopped one.
fn pick_container(
    containers: &[bollard::models::ContainerSummary],
    service: &str,
    project: &str,
) -> Option<String> {
    let label = |c: &bollard::models::ContainerSummary, key: &str| {
        c.labels
            .as_ref()
            .and_then(|l| l.get(key))
            .map(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let candidates: Vec<&bollard::models::ContainerSummary> = containers
        .iter()
        .filter(|c| c.id.is_some())
        .filter(|c| label(c, "com.docker.compose.service") == service)
        .filter(|c| label(c, "com.docker.compose.oneoff") == "False")
        .filter(|c| project.is_empty() || label(c, "com.docker.compose.project") == project)
        .collect();
    candidates
        .iter()
        .find(|c| c.state.as_deref() == Some("running"))
        .or_else(|| candidates.first())
        .and_then(|c| c.id.clone())
}

/// Whether the container inspect says the container is running.
fn container_running(inspect: &ContainerInspectResponse) -> bool {
    inspect
        .state
        .as_ref()
        .and_then(|s| s.running)
        .unwrap_or(false)
        || matches!(
            inspect.state.as_ref().and_then(|s| s.status.as_ref()),
            Some(bollard::models::ContainerStateStatusEnum::RUNNING)
        )
}

impl DockerControl for RealDockerControl {
    async fn run_command(
        &mut self,
        service: Service,
        command: KnownCommand,
        validated_args: &[String],
        stdin: Option<String>,
    ) -> Result<CommandOutput, crate::docker::error::ControlError> {
        if !service.allows_run_command() || command.service() != service {
            return Err(crate::docker::error::ControlError::ServiceDisallowsOperation);
        }
        let timeout = command.timeout();
        let fut = self.run_command_inner(service, command, validated_args, stdin);
        match tokio::time::timeout(timeout, fut).await {
            Ok(result) => result,
            Err(_) => Err(crate::docker::error::ControlError::Timeout),
        }
    }

    async fn restart(
        &mut self,
        service: Service,
        wait_healthy: bool,
        timeout: std::time::Duration,
    ) -> Result<(), crate::docker::error::ControlError> {
        use crate::docker::error::ControlError;
        if !service.allows_restart() {
            return Err(ControlError::ServiceDisallowsOperation);
        }
        let container_id = self.find_container_id(service).await?;
        self.client
            .restart_container(&container_id, Some(RestartContainerOptions { t: 0 }))
            .await
            .map_err(map_bollard_error)?;
        if !wait_healthy {
            return Ok(());
        }
        // Wait until the restarted container reports healthy
        // again (its health check runs on its own interval).
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let info = self.inspect_service(service).await?;
            if info.running && info.healthy {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(ControlError::Timeout);
            }
            tokio::time::sleep(std::time::Duration::from_millis(RESTART_POLL_MS)).await;
        }
    }

    async fn inspect(
        &mut self,
        service: Service,
    ) -> Result<ServiceInfo, crate::docker::error::ControlError> {
        self.inspect_service(service).await
    }

    async fn read_logs(
        &mut self,
        service: Service,
        max_lines: usize,
    ) -> Result<String, crate::docker::error::ControlError> {
        let logs = self.fetch_logs(service, 0).await?;
        // Return the last max_lines lines.
        let lines: Vec<&str> = logs.lines().collect();
        let start = lines.len().saturating_sub(max_lines);
        let tail = lines[start..].join("\n");
        if tail.is_empty() {
            Ok(String::new())
        } else {
            Ok(tail + "\n")
        }
    }

    async fn read_logs_since(
        &mut self,
        service: Service,
        since: i64,
    ) -> Result<String, crate::docker::error::ControlError> {
        self.fetch_logs(service, since).await
    }
}

impl RealDockerControl {
    /// The logs of a service since a time (0: all of them).
    async fn fetch_logs(
        &mut self,
        service: Service,
        since: i64,
    ) -> Result<String, crate::docker::error::ControlError> {
        if !service.allows_read_logs() {
            return Err(crate::docker::error::ControlError::ServiceDisallowsOperation);
        }
        let container_id = self.find_container_id(service).await?;
        let mut logs = String::new();
        let mut stream = self.client.logs(
            &container_id,
            Some(LogsOptions {
                follow: false,
                stdout: true,
                stderr: true,
                since,
                until: 0,
                timestamps: false,
                tail: "all".to_string(),
            }),
        );
        use futures_util::StreamExt;
        while let Some(item) = stream.next().await {
            match item {
                Ok(bollard::container::LogOutput::StdOut { message }) => {
                    logs.push_str(&String::from_utf8_lossy(&message));
                }
                Ok(bollard::container::LogOutput::StdErr { message }) => {
                    logs.push_str(&String::from_utf8_lossy(&message));
                }
                Ok(bollard::container::LogOutput::StdIn { .. })
                | Ok(bollard::container::LogOutput::Console { .. }) => {}
                Err(_) => break,
            }
        }
        Ok(logs)
    }
}

#[cfg(test)]
mod pick_tests {
    use super::pick_container;
    use bollard::models::ContainerSummary;
    use std::collections::HashMap;

    fn container(id: &str, labels: &[(&str, &str)], state: &str) -> ContainerSummary {
        ContainerSummary {
            id: Some(id.to_string()),
            labels: Some(
                labels
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect::<HashMap<_, _>>(),
            ),
            state: Some(state.to_string()),
            ..Default::default()
        }
    }
    fn service(id: &str, project: &str, name: &str, state: &str) -> ContainerSummary {
        container(
            id,
            &[
                ("com.docker.compose.project", project),
                ("com.docker.compose.service", name),
                ("com.docker.compose.oneoff", "False"),
            ],
            state,
        )
    }
    /// A container made by hand from an image built by Compose: the
    /// image's labels, no oneoff label.
    fn from_image(id: &str, project: &str, name: &str) -> ContainerSummary {
        container(
            id,
            &[
                ("com.docker.compose.project", project),
                ("com.docker.compose.service", name),
                ("com.docker.compose.version", "2.39.2"),
            ],
            "running",
        )
    }

    #[test]
    fn the_service_container_is_found() {
        let list = [
            service("a", "p", "imap", "running"),
            service("b", "p", "mta", "running"),
        ];
        assert_eq!(pick_container(&list, "imap", "p").as_deref(), Some("a"));
        assert_eq!(pick_container(&list, "mta", "p").as_deref(), Some("b"));
        assert_eq!(pick_container(&list, "dkim", "p"), None);
    }

    #[test]
    fn a_container_made_from_the_image_is_not_the_service() {
        // Listed first (the newest), as the backup helper was (E5-06).
        let list = [
            from_image("helper", "p", "imap"),
            service("real", "p", "imap", "running"),
        ];
        assert_eq!(pick_container(&list, "imap", "p").as_deref(), Some("real"));
        assert_eq!(
            pick_container(&[from_image("helper", "p", "imap")], "imap", "p"),
            None
        );
    }

    #[test]
    fn a_one_off_container_is_not_the_service() {
        let run = container(
            "run",
            &[
                ("com.docker.compose.project", "p"),
                ("com.docker.compose.service", "imap"),
                ("com.docker.compose.oneoff", "True"),
            ],
            "running",
        );
        let list = [run, service("real", "p", "imap", "running")];
        assert_eq!(pick_container(&list, "imap", "p").as_deref(), Some("real"));
    }

    #[test]
    fn another_project_is_ignored() {
        let list = [
            service("other", "q", "imap", "running"),
            service("mine", "p", "imap", "running"),
        ];
        assert_eq!(pick_container(&list, "imap", "p").as_deref(), Some("mine"));
        assert_eq!(pick_container(&list[..1], "imap", "p"), None);
        // No project known (the tests): any project matches.
        assert_eq!(pick_container(&list, "imap", "").as_deref(), Some("other"));
    }

    #[test]
    fn a_running_container_is_preferred() {
        let list = [
            service("old", "p", "imap", "exited"),
            service("new", "p", "imap", "running"),
        ];
        assert_eq!(pick_container(&list, "imap", "p").as_deref(), Some("new"));
        assert_eq!(
            pick_container(&list[..1], "imap", "p").as_deref(),
            Some("old")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::interface::DockerControl;
    use crate::docker::known_commands::KnownCommand;
    use crate::docker::service::Service;

    #[tokio::test]
    async fn real_control_skips_without_the_stack() {
        let mut control = match RealDockerControl::connect().await {
            Ok(c) => c,
            Err(_) => return,
        };
        if !control.connected().await {
            return;
        }
        // A daemon without the stack (a CI runner) also skips.
        if !matches!(control.inspect(Service::Mta).await, Ok(info) if info.running) {
            return;
        }
        // Inspect the mta container.
        let info = control.inspect(Service::Mta).await.expect("mta inspect");
        assert!(info.running);
        // Run the known "list queue" command of the mta service.
        let command = KnownCommand::ListQueue;
        let args = command.args(&[]);
        let output = control
            .run_command(Service::Mta, command.clone(), &args, None)
            .await
            .expect("list queue");
        assert_eq!(output.exit_code, 0);
        // Read recent logs of the mta container.
        let logs = control.read_logs(Service::Mta, 5).await.expect("logs");
        assert!(!logs.is_empty());
        // The startup check must report no problems when the
        // prototype stack is up.
        let problems = control.check_all_services().await;
        assert!(problems.is_empty(), "startup check problems: {problems:?}");
    }
}
