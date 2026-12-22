// Apply pipeline (Epic 4, ticket E4-06): planning, ordered execution across the
// containers, verification, rollback, journal, crash recovery and reconciliation.

pub mod bootstrap;
pub mod delete;
pub mod exec;
pub mod journal;
pub mod keys;
pub mod plan;
pub mod reconcile;
pub mod verify;
