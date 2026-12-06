#![allow(dead_code)]

use std::fmt;

/// The result of an apply (ticket E4-07, step 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyResult {
    /// The apply ran, all steps succeeded and the new state
    /// was verified (E4-08 will define the verification; for
    /// now the reload steps are the checks).
    AppliedAndVerified,
    /// The apply ran, all steps succeeded, but some
    /// mailbox deletions failed: the result carries a
    /// warning listing what was not deleted (the pending
    /// deletions lines remain in the file).
    AppliedWithWarnings {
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
    /// The apply was refused (another apply is running, or a
    /// precondition failed).
    Refused { reason: String },
}

impl fmt::Display for ApplyResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApplyResult::AppliedAndVerified => write!(f, "Applied and verified"),
            ApplyResult::AppliedWithWarnings { warnings } => {
                write!(f, "Applied and verified with warnings")?;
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
            ApplyResult::Refused { reason } => write!(f, "Refused ({reason})"),
        }
    }
}
