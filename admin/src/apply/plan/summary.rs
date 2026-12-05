#![allow(dead_code)]
// The plan summary for humans (ticket E4-06, step 5).

use super::change::{Change, ChangeSet};
use super::steps::Action;
use super::Plan;

/// The plan summary: a count of steps and verification checks,
/// a flag for any step that interrupts the service (a restart
/// of a signer causes the temporary submission failures
/// recorded in Epic 2), and a short plain-language summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanSummary {
    pub step_count: usize,
    pub verification_count: usize,
    pub interrupts_service: bool,
    pub human: String,
}

/// Produce the summary from a plan and the change set.
pub fn make_summary(plan: &Plan, change_set: &ChangeSet) -> PlanSummary {
    let step_count = plan.steps.len();
    let verification_count = plan
        .steps
        .iter()
        .filter(|s| matches!(s.action, Action::Verify))
        .count();
    let interrupts_service = plan
        .steps
        .iter()
        .any(|s| matches!(s.action, Action::Restart(_)));

    let (created_mailboxes, deleted_mailboxes) = count_mailboxes(change_set);
    let (created_domains, deleted_domains) = count_domains(change_set);
    let catch_all_changes = count_catch_all(change_set);
    let settings_changes = count_settings(change_set);

    // The services that are reloaded or restarted, from the
    // plan steps.
    let mut reloaded: Vec<String> = Vec::new();
    let mut restarted: Vec<String> = Vec::new();
    for step in &plan.steps {
        match &step.action {
            Action::Reload(service) => {
                let name = service.name().to_string();
                if !reloaded.contains(&name) {
                    reloaded.push(name);
                }
            }
            Action::Restart(service) => {
                let name = service.name().to_string();
                if !restarted.contains(&name) {
                    restarted.push(name);
                }
            }
            _ => {}
        }
    }

    let mut human = format!(
        "{created_mailboxes} mailboxes will be created, {deleted_mailboxes} will be deleted (and their stored mail destroyed), {created_domains} domains will be added, {deleted_domains} domains will be removed"
    );
    if catch_all_changes > 0 {
        human.push_str(&format!(", {catch_all_changes} catch-all change(s)"));
    }
    if settings_changes > 0 {
        human.push_str(&format!(", {settings_changes} settings change(s)"));
    }
    human.push_str("; ");
    if reloaded.is_empty() {
        human.push_str("no reload");
    } else {
        human.push_str(&format!("the {} will be reloaded", reloaded.join(" and ")));
    }
    if restarted.is_empty() {
        human.push_str("; no restart");
    } else {
        human.push_str(&format!("; restarts: {}", restarted.join(", ")));
    }
    human.push_str(&format!(
        "; {verification_count} verification check(s); the state file is the commit point"
    ));

    PlanSummary {
        step_count,
        verification_count,
        interrupts_service,
        human,
    }
}

fn count_mailboxes(change_set: &ChangeSet) -> (usize, usize) {
    let mut created = 0;
    let mut deleted = 0;
    for change in &change_set.changes {
        match change {
            Change::MailboxAdded { .. } => created += 1,
            Change::MailboxRemoved { .. } => deleted += 1,
            _ => {}
        }
    }
    (created, deleted)
}

fn count_domains(change_set: &ChangeSet) -> (usize, usize) {
    let mut created = 0;
    let mut deleted = 0;
    for change in &change_set.changes {
        match change {
            Change::DomainAdded { .. } => created += 1,
            Change::DomainRemoved { .. } => deleted += 1,
            _ => {}
        }
    }
    (created, deleted)
}

fn count_catch_all(change_set: &ChangeSet) -> usize {
    change_set
        .changes
        .iter()
        .filter(|c| {
            matches!(
                c,
                Change::CatchAllEnabled { .. } | Change::CatchAllDisabled { .. }
            )
        })
        .count()
}

fn count_settings(change_set: &ChangeSet) -> usize {
    change_set
        .changes
        .iter()
        .filter(|c| matches!(c, Change::SettingChanged { .. }))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::testutil::{base_mail, base_settings, mailbox};
    use crate::state::Domain;

    #[test]
    fn summary_of_an_added_mailbox() {
        let old = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: base_mail(),
        };
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        let mail = crate::state::Mail {
            domains: vec![domain],
        };
        let new = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail,
        };
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        let plan = crate::apply::plan::build_plan(&change_set);
        let summary = make_summary(&plan, &change_set);
        assert!(summary.human.contains("1 mailboxes will be created"));
        assert!(summary
            .human
            .contains("0 will be deleted (and their stored mail destroyed)"));
        assert!(summary.human.contains("0 domains will be added"));
        assert!(summary.human.contains("will be reloaded"));
        assert!(summary.human.contains("imap"));
        assert!(summary.human.contains("mta"));
        assert!(summary.human.contains("; no restart"));
        assert!(summary.human.contains("; 1 verification check(s)"));
        assert!(!summary.interrupts_service);
    }

    #[test]
    fn summary_mentions_deletions() {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice")],
        };
        let old = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![Domain {
                    domain: "client.test".to_string(),
                    enabled: true,
                    catch_all: false,
                    mailboxes: vec![mailbox("alice"), mailbox("bob")],
                }],
            },
        };
        let new = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: crate::state::Mail {
                domains: vec![domain],
            },
        };
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        let plan = crate::apply::plan::build_plan(&change_set);
        let summary = make_summary(&plan, &change_set);
        assert!(summary
            .human
            .contains("1 will be deleted (and their stored mail destroyed)"));
        // The summary must be complete about destructive
        // effects: the plan contains the deletion step.
        assert!(plan
            .steps
            .iter()
            .any(|s| s.name == "delete-mailbox-data:client.test:bob"));
    }
}
