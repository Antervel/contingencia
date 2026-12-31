// Contract tests for the DockerControl interface (ticket E4-05,
// step 12): a single suite that runs against both implementations
// (the fake with scripted answers, and the real one against the
// prototype stack when available).

use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;

/// The contract: a fixed sequence of operations behaves the same
/// for every implementation.
pub async fn contract_basic<C: DockerControl>(control: &mut C) {
    // 1. Run the CheckConfig command of the mta service.
    let command = KnownCommand::CheckConfig;
    let args = command.args(&[]);
    let output = control
        .run_command(Service::Mta, command.clone(), &args, None)
        .await
        .expect("CheckConfig runs");
    assert_eq!(output.exit_code, 0);
    // 2. Inspect the mta service: it exists and is running.
    let info = control.inspect(Service::Mta).await.expect("mta inspect");
    assert_eq!(info.service, Service::Mta);
    assert!(info.running, "mta must be running");
    // 3. Read recent logs of the imap service.
    let logs = control
        .read_logs(Service::Imap, 5)
        .await
        .expect("imap logs");
    // The contract does not fix the log content; it only fixes
    // that the call succeeds.
    let _ = logs;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::fake::FakeDockerControl;
    use crate::docker::real::RealDockerControl;

    #[tokio::test]
    async fn contract_fake() {
        let mut fake = FakeDockerControl::new();
        contract_basic(&mut fake).await;
        // The fake recorded exactly the one CheckConfig call.
        assert_eq!(fake.call_count(), 1);
    }

    #[tokio::test]
    async fn contract_real() {
        // Skip when the prototype stack is not available.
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
        contract_basic(&mut control).await;
    }
}
