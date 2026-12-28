#![allow(dead_code)]

use std::fmt;

/// The result of an apply (ticket E4-07, step 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyResult {
    /// The apply ran, all steps succeeded and the new state
    /// was verified against the live services (E4-08); the
    /// coverage says what the verification tested.
    AppliedAndVerified {
        coverage: crate::apply::verify::Coverage,
    },
    /// The apply ran, all steps succeeded, but some
    /// mailbox deletions failed: the result carries a
    /// warning listing what was not deleted (the pending
    /// deletions lines remain in the file).
    AppliedWithWarnings {
        /// What the verification tested.
        coverage: crate::apply::verify::Coverage,
        /// The warnings for the deletions that failed.
        warnings: Vec<String>,
    },
    /// The change set is empty: nothing to do.
    NothingToDo,
    /// The apply failed after the swap; the rollback restored
    /// the snapshot files and the previous state.
    FailedAndRolledBack {
        /// The name of the failing step.
        failing_step: String,
        /// The error in readable form.
        error: String,
    },
    /// The apply failed and the rollback itself failed.
    FailedAndRollbackFailed { failing_step: String, error: String },
    /// The apply failed before anything live changed (staging, the
    /// pre-check or the snapshot): there was nothing to roll back, and
    /// the staged files and the keys this run created were removed.
    /// (Ticket E5-06: these failures were reported as "rollback
    /// failed", which asks for a repair that is not needed.)
    FailedBeforeChange { failing_step: String, error: String },
    /// The apply was refused (another apply is running, or a
    /// precondition failed).
    Refused { reason: String },
    /// The apply stopped at a step boundary (the service is stopping,
    /// or a test killed it there): nothing was rolled back, and the
    /// journal tells the reconcile at the next start what to finish or
    /// undo (ticket E4-09).
    Interrupted { step: String },
}

impl ApplyResult {
    /// Whether the change was applied and verified with no warning.
    pub fn is_applied_and_verified(&self) -> bool {
        matches!(self, ApplyResult::AppliedAndVerified { .. })
    }
}

impl fmt::Display for ApplyResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApplyResult::AppliedAndVerified { coverage } => {
                write!(f, "Applied and verified ({coverage})")
            }
            ApplyResult::AppliedWithWarnings { coverage, warnings } => {
                writeln!(f, "Applied and verified with warnings ({coverage})")?;
                for w in warnings {
                    writeln!(f, "warning: {w}")?;
                }
                Ok(())
            }
            ApplyResult::NothingToDo => write!(f, "Nothing to do"),
            ApplyResult::FailedAndRolledBack {
                failing_step,
                error,
            } => {
                write!(f, "Failed, rolled back and verified (failing step: {failing_step}; error: {error})")
            }
            ApplyResult::FailedAndRollbackFailed {
                failing_step,
                error,
            } => {
                write!(
                    f,
                    "Failed and rollback failed (failing step: {failing_step}; error: {error})"
                )
            }
            ApplyResult::FailedBeforeChange {
                failing_step,
                error,
            } => {
                write!(
                    f,
                    "Failed before any change, nothing was changed (failing step: {failing_step}; error: {error})"
                )
            }
            ApplyResult::Refused { reason } => write!(f, "Refused ({reason})"),
            ApplyResult::Interrupted { step } => write!(f, "Interrupted at {step}"),
        }
    }
}
