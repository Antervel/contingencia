// Apply pipeline (Epic 4, ticket E4-06): planning, ordered execution across the
// containers, verification, rollback, journal, crash recovery and reconciliation.

pub mod delete;
pub mod exec;
pub mod keys;
pub mod plan;
pub mod verify;
