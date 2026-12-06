#![allow(dead_code)]
// The progress structure (ticket E4-07, step 11): while the
// pipeline runs, publish its progress (the current step
// name, the completed steps, the failures) in a small
// shared status structure that the interface can read by
// polling. The structure holds no secrets.

use std::sync::OnceLock;
use tokio::sync::Mutex;

/// The progress of an apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// The name of the current step (None when idle).
    pub current: Option<String>,
    /// The names of the completed steps.
    pub completed: Vec<String>,
    /// The first failure, if any: (step name, error).
    pub failed: Option<(String, String)>,
    /// Whether the system is inconsistent (set when a
    /// rollback step failed; shown as a prominent warning
    /// until a repair succeeds).
    pub inconsistent: bool,
}

impl Progress {
    pub fn new() -> Self {
        Progress {
            current: None,
            completed: Vec::new(),
            failed: None,
            inconsistent: false,
        }
    }

    pub fn set_current(&mut self, step: &str) {
        self.current = Some(step.to_string());
    }

    pub fn complete(&mut self, step: &str) {
        if let Some(current) = &self.current {
            if current == step {
                self.current = None;
            }
        }
        if !self.completed.iter().any(|s| s == step) {
            self.completed.push(step.to_string());
        }
    }

    pub fn fail(&mut self, step: &str, error: &str) {
        if self.failed.is_none() {
            self.failed = Some((step.to_string(), error.to_string()));
        }
    }

    /// Set the inconsistent marker (a rollback failure).
    pub fn set_inconsistent(&mut self, value: bool) {
        self.inconsistent = value;
    }
}

fn store() -> &'static Mutex<Progress> {
    static STORE: OnceLock<Mutex<Progress>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(Progress::new()))
}

/// Update the progress (set_current).
pub async fn set_current(step: &str) {
    let mut progress = store().lock().await;
    progress.set_current(step);
}

/// Mark a step as completed.
pub async fn complete(step: &str) {
    let mut progress = store().lock().await;
    progress.complete(step);
}

/// Record a failure at a step.
pub async fn fail(step: &str, error: &str) {
    let mut progress = store().lock().await;
    progress.fail(step, error);
}

/// Set the inconsistent marker (a rollback failure).
pub async fn set_inconsistent(value: bool) {
    let mut progress = store().lock().await;
    progress.set_inconsistent(value);
}

/// Reset the progress (for tests).
pub async fn reset() {
    let mut progress = store().lock().await;
    *progress = Progress::new();
}

/// A snapshot of the progress (for polling).
pub async fn snapshot() -> Progress {
    let progress = store().lock().await;
    progress.clone()
}
