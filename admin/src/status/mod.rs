#![allow(dead_code)]
// Status (Epic 4, ticket E4-14): health, queue, logs and operations endpoints.
//
// The shared status the background tasks publish and the pages read
// (ticket E4-09): whether the start-up reconcile is running, its report,
// and the last drift check. The pages must not wait for the reconcile:
// they show "reconciling" and what is known.

use crate::apply::reconcile::Report;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

/// What the background work found.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The start-up reconcile is running: changes are not accepted yet.
    pub reconciling: bool,
    /// The report of the last reconcile (start-up, re-apply or repair).
    pub reconcile: Option<Report>,
    /// When the last reconcile ended (RFC 3339).
    pub reconciled_at: Option<String>,
    /// The report of the last drift check.
    pub drift: Option<Report>,
    /// When the last drift check ended (RFC 3339).
    pub drift_checked_at: Option<String>,
}

impl Status {
    /// Changes can be accepted: the start-up reconcile finished and the
    /// state is valid.
    pub fn accepts_changes(&self) -> bool {
        !self.reconciling
            && self
                .reconcile
                .as_ref()
                .is_some_and(|r| r.invalid_state.is_empty())
    }
}

/// The shared status.
pub type Handle = Arc<Mutex<Status>>;

/// The status the service publishes.
pub fn global() -> Handle {
    static STATUS: OnceLock<Handle> = OnceLock::new();
    STATUS
        .get_or_init(|| {
            Arc::new(Mutex::new(Status {
                reconciling: true,
                ..Status::default()
            }))
        })
        .clone()
}
