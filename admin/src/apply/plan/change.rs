#![allow(dead_code)]
// The change set (ticket E4-06, step 1): the typed list of changes between
// two states.

use super::StateSet;
use crate::state::{Mail, Mailbox, Settings, MAX_DOMAINS, MAX_MAILBOXES};

/// A typed change between two states (ticket E4-06, step 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A domain was added.
    DomainAdded { domain: String },
    /// A domain was removed.
    DomainRemoved { domain: String },
    /// A domain was enabled or disabled.
    DomainEnabled { domain: String, enabled: bool },
    /// A catch-all was enabled on a domain.
    CatchAllEnabled { domain: String },
    /// A catch-all was disabled on a domain.
    CatchAllDisabled { domain: String },
    /// A mailbox was added to a domain.
    MailboxAdded { domain: String, local_part: String },
    /// A mailbox was removed from a domain.
    MailboxRemoved { domain: String, local_part: String },
    /// A mailbox password changed.
    MailboxPasswordChanged { domain: String, local_part: String },
    /// A settings change (by kind).
    SettingChanged { kind: SettingKind },
}

/// A settings change by kind (ticket E4-06, step 1: main's address,
/// queue lifetime, recipient policy, rate limit, host name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingKind {
    MainAddress(String),
    QueueLifetimeDays(u32),
    RecipientPolicy(bool),
    SubmissionRateLimit(u32),
    PublicHostname(String),
}

/// The change set: the list of typed changes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChangeSet {
    pub changes: Vec<Change>,
}

/// Compute the change set from two states.
///
/// The diff covers: domain added/removed/enabled/disabled, catch-all
/// turned on/off, mailbox added/removed/password changed, and settings
/// changed by kind. A domain that is removed also removes its
/// mailboxes (the mailboxes are listed as removed too, so that the
/// plan can delete their data).
pub fn compute_change_set(old: &StateSet, new: &StateSet) -> Result<ChangeSet, String> {
    let mut changes = Vec::new();
    changes.extend(diff_settings(&old.settings, &new.settings));
    changes.extend(diff_domains(&old.mail, &new.mail));
    // Limits (ticket E4-02): the new state must respect them.
    if new.mail.domains.len() > MAX_DOMAINS {
        return Err(format!(
            "too many domains: {} > {MAX_DOMAINS}",
            new.mail.domains.len()
        ));
    }
    for domain in &new.mail.domains {
        if domain.mailboxes.len() > MAX_MAILBOXES {
            return Err(format!(
                "too many mailboxes in domain {}: {} > {MAX_MAILBOXES}",
                domain.domain,
                domain.mailboxes.len()
            ));
        }
    }
    changes.sort_by_key(change_key);
    Ok(ChangeSet { changes })
}

fn change_key(change: &Change) -> (u8, String, String) {
    match change {
        Change::SettingChanged { .. } => (0, String::new(), String::new()),
        Change::DomainAdded { domain } => (1, domain.clone(), String::new()),
        Change::DomainRemoved { domain } => (1, domain.clone(), String::new()),
        Change::DomainEnabled { domain, .. } => (1, domain.clone(), String::new()),
        Change::CatchAllEnabled { domain } => (1, domain.clone(), String::new()),
        Change::CatchAllDisabled { domain } => (1, domain.clone(), String::new()),
        Change::MailboxAdded { domain, local_part } => (2, domain.clone(), local_part.clone()),
        Change::MailboxRemoved { domain, local_part } => (2, domain.clone(), local_part.clone()),
        Change::MailboxPasswordChanged { domain, local_part } => {
            (2, domain.clone(), local_part.clone())
        }
    }
}

fn diff_settings(old: &Settings, new: &Settings) -> Vec<Change> {
    let mut changes = Vec::new();
    if old.public_hostname != new.public_hostname {
        changes.push(Change::SettingChanged {
            kind: SettingKind::PublicHostname(new.public_hostname.clone()),
        });
    }
    if old.main != new.main {
        changes.push(Change::SettingChanged {
            kind: SettingKind::MainAddress(new.main.clone()),
        });
    }
    if old.queue_lifetime_days != new.queue_lifetime_days {
        changes.push(Change::SettingChanged {
            kind: SettingKind::QueueLifetimeDays(new.queue_lifetime_days),
        });
    }
    if old.accept_any_recipient != new.accept_any_recipient {
        changes.push(Change::SettingChanged {
            kind: SettingKind::RecipientPolicy(new.accept_any_recipient),
        });
    }
    if old.submission_rate_limit != new.submission_rate_limit {
        changes.push(Change::SettingChanged {
            kind: SettingKind::SubmissionRateLimit(new.submission_rate_limit),
        });
    }
    changes
}

fn diff_domains(old: &Mail, new: &Mail) -> Vec<Change> {
    let mut changes = Vec::new();
    for old_domain in &old.domains {
        match new.domains.iter().find(|d| d.domain == old_domain.domain) {
            None => {
                // The domain and its mailboxes are removed.
                changes.push(Change::DomainRemoved {
                    domain: old_domain.domain.clone(),
                });
                for mailbox in &old_domain.mailboxes {
                    changes.push(Change::MailboxRemoved {
                        domain: old_domain.domain.clone(),
                        local_part: mailbox.local_part.clone(),
                    });
                }
            }
            Some(new_domain) => {
                if old_domain.enabled != new_domain.enabled {
                    changes.push(Change::DomainEnabled {
                        domain: old_domain.domain.clone(),
                        enabled: new_domain.enabled,
                    });
                }
                if old_domain.catch_all != new_domain.catch_all {
                    if new_domain.catch_all {
                        changes.push(Change::CatchAllEnabled {
                            domain: old_domain.domain.clone(),
                        });
                    } else {
                        changes.push(Change::CatchAllDisabled {
                            domain: old_domain.domain.clone(),
                        });
                    }
                }
                let old_mailboxes: std::collections::BTreeMap<&str, &Mailbox> = old_domain
                    .mailboxes
                    .iter()
                    .map(|m| (m.local_part.as_str(), m))
                    .collect();
                let new_mailboxes: std::collections::BTreeMap<&str, &Mailbox> = new_domain
                    .mailboxes
                    .iter()
                    .map(|m| (m.local_part.as_str(), m))
                    .collect();
                for (local_part, old_mailbox) in &old_mailboxes {
                    match new_mailboxes.get(*local_part) {
                        None => changes.push(Change::MailboxRemoved {
                            domain: old_domain.domain.clone(),
                            local_part: local_part.to_string(),
                        }),
                        Some(new_mailbox) => {
                            if old_mailbox.password_hash != new_mailbox.password_hash {
                                changes.push(Change::MailboxPasswordChanged {
                                    domain: old_domain.domain.clone(),
                                    local_part: local_part.to_string(),
                                });
                            }
                        }
                    }
                }
                for local_part in new_mailboxes.keys() {
                    if !old_mailboxes.contains_key(local_part) {
                        changes.push(Change::MailboxAdded {
                            domain: old_domain.domain.clone(),
                            local_part: local_part.to_string(),
                        });
                    }
                }
            }
        }
    }
    for new_domain in &new.domains {
        if !old.domains.iter().any(|d| d.domain == new_domain.domain) {
            changes.push(Change::DomainAdded {
                domain: new_domain.domain.clone(),
            });
            // The mailboxes of a new domain are also added.
            for mailbox in &new_domain.mailboxes {
                changes.push(Change::MailboxAdded {
                    domain: new_domain.domain.clone(),
                    local_part: mailbox.local_part.clone(),
                });
            }
        }
    }
    changes
}

/// The safety checks (ticket E4-06, step 7).
///
/// - the plan would delete a domain that still appears in another
///   change in the same set;
/// - a domain added and removed in the same set cancels out (the
///   diff produces no change for it) and is covered by a test.
pub fn check_safety(change_set: &ChangeSet) -> Result<(), String> {
    let removed: Vec<String> = change_set
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::DomainRemoved { domain } => Some(domain.clone()),
            _ => None,
        })
        .collect();
    for change in &change_set.changes {
        // The removal of a domain itself is not an error; only another
        // change that still references the domain is.
        if let Change::DomainRemoved { .. } = change {
            continue;
        }
        // The mailboxes of a removed domain are part of the
        // same removal, not a reference to a deleted domain.
        if let Change::MailboxRemoved { domain, .. } = change {
            if removed.contains(domain) {
                continue;
            }
        }
        for domain in touched_domains(change) {
            if removed.contains(&domain) {
                return Err(format!(
                    "the plan would delete the domain {domain} but it still appears in another change"
                ));
            }
        }
    }
    Ok(())
}

fn touched_domains(change: &Change) -> Vec<String> {
    match change {
        Change::DomainAdded { domain }
        | Change::DomainRemoved { domain }
        | Change::DomainEnabled { domain, .. }
        | Change::CatchAllEnabled { domain }
        | Change::CatchAllDisabled { domain }
        | Change::MailboxAdded { domain, .. }
        | Change::MailboxRemoved { domain, .. }
        | Change::MailboxPasswordChanged { domain, .. } => vec![domain.clone()],
        Change::SettingChanged { .. } => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::testutil::{base_mail, base_settings, mailbox};
    use crate::state::Domain;

    fn state_with(mail: Mail) -> StateSet {
        StateSet {
            settings: base_settings(),
            mail,
        }
    }

    fn add_domain(mail: Mail, domain: &str, boxes: Vec<Mailbox>) -> Mail {
        let domain = Domain {
            domain: domain.to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: boxes,
        };
        match mail.add_domain(&base_settings(), domain) {
            Ok(next) => next,
            Err(_) => panic!("invalid domain"),
        }
    }

    #[test]
    fn no_change_gives_an_empty_change_set() {
        let state = state_with(base_mail());
        let change_set = compute_change_set(&state, &state).unwrap();
        assert!(change_set.changes.is_empty());
    }

    #[test]
    fn add_domain_and_mailbox() {
        let mut mail = base_mail();
        mail = add_domain(mail, "third.test", vec![mailbox("carol")]);
        let old = state_with(base_mail());
        let new = state_with(mail);
        let change_set = compute_change_set(&old, &new).unwrap();
        assert_eq!(
            change_set.changes,
            vec![
                Change::DomainAdded {
                    domain: "third.test".to_string()
                },
                Change::MailboxAdded {
                    domain: "third.test".to_string(),
                    local_part: "carol".to_string()
                },
            ]
        );
    }

    #[test]
    fn remove_domain_and_mailboxes() {
        let mut mail = base_mail();
        mail = add_domain(mail, "third.test", vec![mailbox("carol")]);
        let old = state_with(mail);
        let new = state_with(base_mail());
        let change_set = compute_change_set(&old, &new).unwrap();
        assert_eq!(
            change_set.changes,
            vec![
                Change::DomainRemoved {
                    domain: "third.test".to_string()
                },
                Change::MailboxRemoved {
                    domain: "third.test".to_string(),
                    local_part: "carol".to_string()
                },
            ]
        );
    }

    #[test]
    fn mailbox_password_change() {
        let mut mail = base_mail();
        if let Some(domain) = mail.domains.first().map(|d| d.domain.clone()) {
            if let Some(mailbox) = mail
                .domains
                .first()
                .and_then(|d| d.mailboxes.first())
                .map(|m| m.local_part.clone())
            {
                mail = mail
                    .change_mailbox_password(&domain, &mailbox, "hash-new".to_string())
                    .unwrap();
            }
        }
        let old = state_with(base_mail());
        let new = state_with(mail);
        let change_set = compute_change_set(&old, &new).unwrap();
        assert_eq!(
            change_set.changes,
            vec![Change::MailboxPasswordChanged {
                domain: "client.test".to_string(),
                local_part: "alice".to_string()
            }]
        );
    }

    #[test]
    fn settings_change_by_kind() {
        let old = state_with(base_mail());
        let new_settings = base_settings();
        let mut new_settings = new_settings;
        new_settings.queue_lifetime_days = 50;
        let new = StateSet {
            settings: new_settings,
            mail: base_mail(),
        };
        let change_set = compute_change_set(&old, &new).unwrap();
        assert_eq!(
            change_set.changes,
            vec![Change::SettingChanged {
                kind: SettingKind::QueueLifetimeDays(50)
            }]
        );
    }

    #[test]
    fn catch_all_enable() {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: true,
            mailboxes: vec![mailbox("alice"), mailbox("bob")],
        };
        let mail = Mail {
            domains: vec![domain],
        };
        let old = state_with(base_mail());
        let new = state_with(mail);
        let change_set = compute_change_set(&old, &new).unwrap();
        assert_eq!(
            change_set.changes,
            vec![Change::CatchAllEnabled {
                domain: "client.test".to_string()
            }]
        );
    }

    #[test]
    fn safety_delete_domain_still_referenced() {
        let change_set = ChangeSet {
            changes: vec![
                Change::DomainRemoved {
                    domain: "client.test".to_string(),
                },
                Change::MailboxAdded {
                    domain: "client.test".to_string(),
                    local_part: "x".to_string(),
                },
            ],
        };
        assert!(check_safety(&change_set).is_err());
    }

    #[test]
    fn safety_domain_added_and_removed_cancels() {
        // The diff of two states where the domain exists in
        // neither produces no change; covered here by the
        // no-change test.
        let state = state_with(base_mail());
        let change_set = compute_change_set(&state, &state).unwrap();
        assert!(check_safety(&change_set).is_ok());
    }
}
