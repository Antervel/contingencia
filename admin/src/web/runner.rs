// How the web layer runs the apply pipeline (tickets E4-11 to E4-14): a
// change (an apply from one state to another) or a reconcile (the first
// apply after the setup, the re-apply and the repair). The service runs them
// against the real containers; the tests against the fake control layer.

use crate::apply::exec::pipeline::Executor;
use crate::apply::exec::result::ApplyResult;
use crate::apply::plan::StateSet;
use crate::apply::reconcile::Report;
use crate::apply::verify::Login;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

/// Work for the pipeline.
pub enum Work {
    /// Make the live system match the state files.
    Reconcile,
    /// Apply the change from `old` to `new`; `logins` are the passwords the
    /// request set.
    Apply {
        old: Box<StateSet>,
        new: Box<StateSet>,
        logins: Vec<Login>,
    },
    /// Create a new key for a domain whose key is missing (the explicit,
    /// confirmed action of ticket E4-08 step 8), then reconcile so the
    /// signer tables list it.
    ReplaceKey { domain: String },
    /// The components and the queue, for the status page (read-only).
    Status,
    /// Ask the mail server to deliver its queue now (ticket E4-14).
    Flush,
    /// The last lines of a component's log.
    Logs { service: Service, lines: usize },
    /// The drift check (read-only).
    CheckDrift,
}

/// What the pipeline did.
#[derive(Debug)]
pub enum Done {
    Reconciled(Box<Report>),
    Applied(ApplyResult),
    Status(Box<super::statuspage::Snapshot>),
    /// The messages still queued after the flush, if they could be counted.
    Flushed(Option<usize>),
    Logs(Result<String, String>),
}

/// Runs work against the containers; an error means the containers could
/// not be reached at all.
pub type Runner =
    Arc<dyn Fn(Work) -> Pin<Box<dyn Future<Output = Result<Done, String>> + Send>> + Send + Sync>;

/// The executor of the service's volumes.
fn executor(data_dir: &Path, keys_dir: &Path) -> Executor {
    Executor::new(data_dir.to_path_buf()).with_keys_dir(keys_dir.to_path_buf())
}

async fn run<C: DockerControl>(executor: Executor, control: &mut C, work: Work) -> Done {
    match work {
        Work::Reconcile => Done::Reconciled(Box::new(executor.reconcile(control).await)),
        Work::Apply { old, new, logins } => Done::Applied(
            executor
                .apply_with_logins(control, *old, *new, &logins)
                .await,
        ),
        Work::ReplaceKey { domain } => {
            let keys_dir = executor.keys_dir.clone();
            if let Err(e) = crate::apply::keys::replace_key(control, &keys_dir, &domain, true).await
            {
                return Done::Applied(ApplyResult::Refused {
                    reason: format!("the new key could not be created: {e}"),
                });
            }
            Done::Reconciled(Box::new(executor.reconcile(control).await))
        }
        Work::Status => Done::Status(Box::new(super::statuspage::gather(control).await)),
        Work::Flush => {
            let _ = control
                .run_command(Service::Mta, KnownCommand::FlushQueue, &[], None)
                .await;
            // A short wait, then what is left.
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            Done::Flushed(
                super::statuspage::queue(control)
                    .await
                    .ok()
                    .map(|q| q.count),
            )
        }
        Work::Logs { service, lines } => Done::Logs(
            control
                .read_logs(service, lines)
                .await
                .map_err(|e| e.to_string()),
        ),
        Work::CheckDrift => Done::Reconciled(Box::new(executor.check_drift(control).await)),
    }
}

/// The runner of the service: the real Docker control.
pub fn real(data_dir: PathBuf, keys_dir: PathBuf) -> Runner {
    Arc::new(move |work| {
        let executor = executor(&data_dir, &keys_dir);
        Box::pin(async move {
            let mut control = crate::docker::real::RealDockerControl::connect()
                .await
                .map_err(|e| format!("the containers cannot be reached: {e}"))?;
            Ok(run(executor, &mut control, work).await)
        })
    })
}

/// A runner over a fake control layer that reads the config volume like the
/// real services (tests).
#[cfg(test)]
pub fn fake(
    data_dir: PathBuf,
    keys_dir: PathBuf,
    control: Arc<tokio::sync::Mutex<crate::docker::fake::FakeDockerControl>>,
) -> Runner {
    Arc::new(move |work| {
        let executor = executor(&data_dir, &keys_dir)
            .with_progress(crate::apply::exec::progress::Handle::default());
        let control = control.clone();
        Box::pin(async move {
            let mut control = control.lock().await;
            Ok(run(executor, &mut *control, work).await)
        })
    })
}
