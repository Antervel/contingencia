#![allow(dead_code)]
// The ordering rules (ticket E4-06, step 3), checked on a plan.

use super::steps::{Action, Plan, Step, Target};

fn is_key_create(step: &Step) -> bool {
    matches!(step.action, Action::CreateKey)
}

fn is_key_delete(step: &Step) -> bool {
    matches!(step.action, Action::DeleteKey)
}

fn is_delete_mail_data(step: &Step) -> bool {
    matches!(step.action, Action::DeleteMailboxData)
}

fn is_signer_file_step(step: &Step) -> bool {
    matches!(&step.target, Target::FileStore(f) if f.contains("generated/dkim"))
}

fn is_mail_file_step(step: &Step) -> bool {
    matches!(&step.target, Target::FileStore(f) if {
        f.contains("generated/postfix") || f == "generated/dovecot/users"
    })
}

fn is_postfix_file_step(step: &Step) -> bool {
    matches!(&step.target, Target::FileStore(f) if f.starts_with("generated/postfix"))
}

fn is_users_file_step(step: &Step) -> bool {
    matches!(&step.target, Target::FileStore(f) if f == "generated/dovecot/users")
}

fn is_reload_mta(step: &Step) -> bool {
    matches!(&step.action, Action::Reload(s) if *s == crate::docker::service::Service::Mta)
}

fn is_reload_imap(step: &Step) -> bool {
    matches!(&step.action, Action::Reload(s) if *s == crate::docker::service::Service::Imap)
}

fn is_reload_any(step: &Step) -> bool {
    matches!(step.action, Action::Reload(_))
}

fn is_verify(step: &Step) -> bool {
    matches!(step.action, Action::Verify)
}

fn is_commit(step: &Step) -> bool {
    matches!(step.action, Action::CommitState)
}

fn is_delete_step(step: &Step) -> bool {
    is_key_delete(step) || is_delete_mail_data(step)
}

fn is_file_step(step: &Step) -> bool {
    is_signer_file_step(step) || is_mail_file_step(step)
}

/// The ordering rule violations of a plan.
///
/// The rules (ticket E4-06, step 3):
/// 1. for anything that adds capability: the key (when a
///    new domain), then the signer (written and restarted
///    until healthy and verified), then the mail server and
///    mailbox server files;
/// 2. for anything that removes capability: the reverse (mail
///    files first, then the signer's entry, the key files and
///    the stored mail last, and only after the new state is
///    committed);
/// 3. reloads happen after all the files of a container are
///    in place, one reload per container;
/// 4. verification runs after all reloads;
/// 5. the state file is written last, as the commit point;
///    mail-data deletion and key deletion come after the
///    commit.
pub fn ordering_violations(plan: &Plan) -> Vec<String> {
    // One index vector per class, in the order the rules
    // require.
    let idx = |pred: fn(&Step) -> bool| -> Vec<usize> {
        (0..plan.steps.len())
            .filter(|&i| pred(&plan.steps[i]))
            .collect()
    };
    let classes: Vec<(&str, Vec<usize>)> = vec![
        ("key create", idx(is_key_create)),
        ("signer files", idx(is_signer_file_step)),
        ("mail files", idx(is_mail_file_step)),
        ("postfix files", idx(is_postfix_file_step)),
        ("users files", idx(is_users_file_step)),
        ("all file steps", {
            let mut v: Vec<usize> = (0..plan.steps.len())
                .filter(|&i| {
                    is_file_step(&plan.steps[i])
                        || is_postfix_file_step(&plan.steps[i])
                        || is_users_file_step(&plan.steps[i])
                })
                .collect();
            v.sort();
            v.dedup();
            v
        }),
        ("mta reload", idx(is_reload_mta)),
        ("imap reload", idx(is_reload_imap)),
        ("all reloads", idx(is_reload_any)),
        ("verification", idx(is_verify)),
        ("commit", idx(is_commit)),
        ("key and mail data deletions", idx(is_delete_step)),
    ];

    // The rules as ordered pairs: (before, after). The remove
    // rules (mail files before the signer's entry, deletions
    // after the commit) only apply when the plan has
    // removals.
    let has_removes = classes
        .iter()
        .find(|(name, _)| *name == "key and mail data deletions")
        .map(|(_, v)| !v.is_empty())
        .unwrap_or(false);
    let has_key_create = classes
        .iter()
        .find(|(name, _)| *name == "key create")
        .map(|(_, v)| !v.is_empty())
        .unwrap_or(false);
    let mut pairs: Vec<(&str, &str)> = vec![
        ("postfix files", "mta reload"),
        ("users files", "imap reload"),
        ("all file steps", "all reloads"),
        ("all reloads", "verification"),
        ("verification", "commit"),
    ];
    if has_key_create {
        pairs.insert(0, ("key create", "signer files"));
        pairs.insert(1, ("signer files", "mail files"));
    }
    if has_removes {
        pairs.push(("mail files", "signer files"));
        pairs.push(("commit", "key and mail data deletions"));
    }
    let mut violations = Vec::new();
    for (before, after) in pairs {
        let b = classes
            .iter()
            .find(|(name, _)| *name == before)
            .unwrap()
            .1
            .clone();
        let a = classes
            .iter()
            .find(|(name, _)| *name == after)
            .unwrap()
            .1
            .clone();
        check_order(&mut violations, &format!("{before} before {after}"), &b, &a);
    }
    // Rule 3: one reload per container.
    for (name, indices) in classes.iter() {
        if (*name == "mta reload" || *name == "imap reload") && indices.len() > 1 {
            violations.push(format!("{name}: more than one reload per container"));
        }
    }
    violations
}

fn check_order(violations: &mut Vec<String>, description: &str, before: &[usize], after: &[usize]) {
    for b in before {
        for a in after {
            if *b > *a {
                violations.push(format!(
                    "{description}: the step at position {} comes after the step at position {}",
                    b, a
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::testutil::random_pair;

    fn plan_of_pair() -> Plan {
        let (old, new) = random_pair();
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        crate::apply::plan::build_plan(&change_set)
    }

    #[test]
    fn ordering_rules_hold_for_a_combined_change_set() {
        // A combined change set: a domain with a mailbox is
        // added, a mailbox password changes and the queue
        // lifetime changes.
        let old = crate::apply::plan::StateSet {
            settings: crate::apply::plan::testutil::base_settings(),
            mail: crate::apply::plan::testutil::base_mail(),
        };
        let mail = crate::apply::plan::testutil::base_mail()
            .add_mailbox(
                &crate::apply::plan::testutil::base_settings(),
                "client.test",
                crate::state::Mailbox {
                    local_part: "carol".to_string(),
                    password_hash: "hash".to_string(),
                },
            )
            .unwrap();
        let mut settings = crate::apply::plan::testutil::base_settings();
        settings.queue_lifetime_days = 50;
        let new = crate::apply::plan::StateSet { settings, mail };
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        assert!(!change_set.changes.is_empty());
        let plan = crate::apply::plan::build_plan(&change_set);
        let violations = ordering_violations(&plan);
        assert!(violations.is_empty(), "violations: {violations:?}");
    }

    #[test]
    fn ordering_rules_hold_for_random_pairs() {
        for _ in 0..50 {
            let plan = plan_of_pair();
            let violations = ordering_violations(&plan);
            assert!(violations.is_empty(), "violations: {violations:?}");
        }
    }

    /// The 5000-pair run (ticket E4-06, acceptance criteria:
    /// the ordering rules hold for at least 5000 random state
    /// pairs). Run with `cargo test apply::plan::order -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ordering_property_5000_pairs() {
        let mut count = 0;
        for _ in 0..5000 {
            let plan = plan_of_pair();
            let violations = ordering_violations(&plan);
            assert!(violations.is_empty(), "violations: {violations:?}");
            count += 1;
        }
        println!("ordering property: {count} random state pairs checked");
    }
}
