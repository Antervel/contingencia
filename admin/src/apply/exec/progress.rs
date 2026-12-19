#![allow(dead_code)]
// The progress structure (ticket E4-07, step 11): while the
// pipeline runs, publish its progress (the current step
// name, the completed steps, the failures) in a small
// shared status structure that the interface can read by
// polling. The structure holds no secrets.

use std::sync::{Arc, OnceLock};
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

    /// Start a new apply: clear the steps and the failure
    /// of the previous apply. The inconsistent marker is
    /// kept: it stays until a repair succeeds.
    pub fn begin(&mut self) {
        self.current = None;
        self.completed.clear();
        self.failed = None;
    }
}

impl Default for Progress {
    fn default() -> Self {
        Self::new()
    }
}

/// A shared progress structure. The executor writes the
/// global one; tests give each executor its own, so
/// parallel tests do not see each other's steps.
pub type Handle = Arc<Mutex<Progress>>;

/// The progress the interface polls.
pub fn global() -> Handle {
    static STORE: OnceLock<Handle> = OnceLock::new();
    STORE.get_or_init(Handle::default).clone()
}

/// A snapshot of the global progress (for polling).
pub async fn snapshot() -> Progress {
    global().lock().await.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new apply starts with no steps and no failure, but
    /// the inconsistent marker of an earlier rollback failure
    /// stays.
    #[test]
    fn begin_clears_the_previous_apply_but_keeps_the_marker() {
        let mut progress = Progress::new();
        progress.set_current("reload:mta");
        progress.complete("write:generated/postfix/relay_domains");
        progress.fail("reload:mta", "exit 1");
        progress.set_inconsistent(true);
        progress.begin();
        assert!(progress.current.is_none());
        assert!(progress.completed.is_empty());
        assert!(progress.failed.is_none());
        assert!(progress.inconsistent);
    }
}
