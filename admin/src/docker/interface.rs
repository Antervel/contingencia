// Control layer interface (Epic 4, ticket E4-05, part A).
//
// The interface offers the operations of the ticket: run a known
// command, restart, inspect health and state, read recent logs and
// check that all expected services exist.

use std::time::Duration;

use crate::docker::error::CommandOutput;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;

/// Errors that are specific to an implementation (e.g. the Docker
/// API returns a specific error). The control layer converts them
/// into `ControlError`.
#[derive(Debug)]
pub enum ControlErrorDetail {
    /// The Docker socket is missing or not readable.
    SocketMissing,
    /// The Docker daemon refused the call.
    DaemonRefused,
    /// The requested container does not exist.
    ContainerNotFound,
    /// The container exists but is not running.
    ContainerNotRunning,
    /// The command does not exist in the container.
    CommandNotFound,
    /// The command timed out (it may still be running inside the
    /// container).
    Timeout,
}

/// The health and state of a service, from the Docker inspect API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInfo {
    /// The service name.
    pub service: Service,
    /// Whether the container is running.
    pub running: bool,
    /// Whether the container is healthy (or, if no health check
    /// exists, running).
    pub healthy: bool,
    /// The image identity (for example the image ID or name).
    pub image: Option<String>,
    /// The labels of the container (or of the image).
    pub labels: std::collections::BTreeMap<String, String>,
    /// The restart count.
    pub restart_count: u64,
    /// The start time (RFC 3339-ish, as the implementation reports).
    pub started_at: Option<String>,
}

/// The control layer interface (ticket E4-05, step 1).
///
/// The trait is implemented by the real layer (Part B) and by the
/// fake (Part C). The contract tests run against both.
pub trait DockerControl {
    /// Run a known command in a service's container. The `validated`
    /// arguments are the validated values for the command's free
    /// arguments. The output is capped at the command's maximum
    /// output size; if the output is cut, the result reports it.
    /// The password (when the command reads one from standard
    /// input) must be given through the `stdin` parameter; it is
    /// written to the container's standard input and closed
    /// afterwards (the caller passes `None` when the command does
    /// not read standard input).
    async fn run_command(
        &mut self,
        service: Service,
        command: KnownCommand,
        validated_args: &[String],
        stdin: Option<String>,
    ) -> Result<CommandOutput, crate::docker::error::ControlError>;

    /// Restart a service's container, optionally waiting until it
    /// is healthy, with a time limit.
    async fn restart(
        &mut self,
        service: Service,
        wait_healthy: bool,
        timeout: Duration,
    ) -> Result<(), crate::docker::error::ControlError>;

    /// Inspect the health and state of a service.
    async fn inspect(
        &mut self,
        service: Service,
    ) -> Result<ServiceInfo, crate::docker::error::ControlError>;

    /// Read the recent logs of a service: the last N lines.
    async fn read_logs(
        &mut self,
        service: Service,
        max_lines: usize,
    ) -> Result<String, crate::docker::error::ControlError>;

    /// Read the logs a service wrote since a time (seconds since the
    /// Unix epoch, inclusive). The default reads the recent logs with
    /// no time limit; the real layer and the fake filter by time.
    async fn read_logs_since(
        &mut self,
        service: Service,
        since: i64,
    ) -> Result<String, crate::docker::error::ControlError> {
        let _ = since;
        self.read_logs(service, 10_000).await
    }
}
