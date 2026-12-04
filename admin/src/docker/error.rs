// Control layer errors (Epic 4, ticket E4-05, part A).
//
// Every failure has its own variant, so the interface can answer with a
// readable message.

/// The result of a command run in a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// The exit code of the command (the exit code of a command that
    /// timed out is not an exit code; it is reported as
    /// `ControlError::Timeout`).
    pub exit_code: i32,
    /// Standard output (truncated at the cap).
    pub stdout: String,
    /// Standard error (truncated at the cap).
    pub stderr: String,
    /// Whether the output was cut at the cap.
    pub output_cut: bool,
}

/// Errors of the control layer (ticket E4-05, step 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlError {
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
    /// The command timed out (the command may still be running
    /// inside the container).
    Timeout,
    /// The output of the command was cut at the cap.
    OutputCut,
    /// The service does not allow the operation (for example, a
    /// command in `webmail`).
    ServiceDisallowsOperation,
    /// The service is unknown.
    UnknownService,
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ControlError::SocketMissing => write!(f, "docker socket missing or not readable"),
            ControlError::DaemonRefused => write!(f, "docker daemon refused the call"),
            ControlError::ContainerNotFound => write!(f, "container not found"),
            ControlError::ContainerNotRunning => write!(f, "container is not running"),
            ControlError::CommandNotFound => write!(f, "command not found in the container"),
            ControlError::Timeout => write!(f, "command timed out"),
            ControlError::OutputCut => write!(f, "output cut at the cap"),
            ControlError::ServiceDisallowsOperation => {
                write!(f, "operation not allowed for this service")
            }
            ControlError::UnknownService => write!(f, "unknown service"),
        }
    }
}

impl std::error::Error for ControlError {}
