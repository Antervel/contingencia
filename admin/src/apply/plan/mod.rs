#![allow(dead_code)]
// Apply planning (Epic 4, ticket E4-06): the change set (the
// difference between two states), the ordered plan (steps),
// the ordering rules, the summary for humans and the safety
// checks.
//
// The plan is pure data: it does not use the control layer,
// the files, the clock or randomness (ticket E4-06,
// acceptance criteria).

pub mod change;
pub mod order;
pub mod steps;
pub mod summary;

use crate::apply::plan::change::ChangeSet;
use crate::apply::plan::order::ordering_violations;
use crate::apply::plan::steps::Plan;
use crate::apply::plan::summary::PlanSummary;
use crate::state::{Mail, Settings};

/// A state set: the settings and the mail state (ticket E4-06, step 1).
#[derive(Debug, Clone, PartialEq)]
pub struct StateSet {
    pub settings: Settings,
    pub mail: Mail,
}

/// The plan error (ticket E4-06, step 7: safety checks return a
/// clear error).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    StateValidation { message: String },
    SafetyViolation(String),
}

/// Compute the change set from two states (ticket E4-06, step 1).
///
/// Both states are validated first; the change set is computed
/// from the two states and then checked for safety (the
/// ticket's step 7 rules).
pub fn compute_change_set(old: &StateSet, new: &StateSet) -> Result<ChangeSet, PlanError> {
    validate_state(old, "the old state")?;
    validate_state(new, "the new state")?;
    let change_set = change::compute_change_set(old, new)
        .map_err(|e| PlanError::StateValidation { message: e })?;
    change::check_safety(&change_set).map_err(PlanError::SafetyViolation)?;
    Ok(change_set)
}

fn validate_state(state: &StateSet, what: &str) -> Result<(), PlanError> {
    state
        .settings
        .validate()
        .map_err(|e| PlanError::StateValidation {
            message: format!("{what}: invalid settings: {e:?}"),
        })?;
    state
        .mail
        .validate(&state.settings)
        .map_err(|e| PlanError::StateValidation {
            message: format!("{what}: invalid mail state: {e:?}"),
        })?;
    Ok(())
}

/// Build the plan from a change set (ticket E4-06, step 2 and
/// step 3).
pub fn build_plan(change_set: &ChangeSet) -> Plan {
    steps::build_plan(change_set)
}

/// The ordering rule violations of a plan (ticket E4-06, step 3).
pub fn check_ordering(plan: &Plan) -> Vec<String> {
    ordering_violations(plan)
}

/// The plan summary for humans (ticket E4-06, step 5).
pub fn summarize(plan: &Plan, change_set: &ChangeSet) -> PlanSummary {
    summary::make_summary(plan, change_set)
}

#[cfg(test)]
pub mod testutil;
