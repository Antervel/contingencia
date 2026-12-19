#![allow(dead_code)]
// The plan: an ordered list of steps (ticket E4-06, step 2).
//
// Each step has a stable name, a target (a container or the file
// store), an action (create key; write generated files; reload
// service X; restart service X; verify; delete mailbox data; delete
// key; commit the state) and the data it needs. The plan is built
// from the change set with the rules of the apply sequence tables;
// the ordering rules are checked by `order::ordering_violations`.

use crate::apply::plan::change::{Change, ChangeSet, SettingKind};
use crate::docker::service::Service;

/// The direction of a step: for adds the capability is created,
/// for removes it is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Add,
    Remove,
}

/// The target of a step: the file store, a container, the keys
/// volume, or nothing (for the verify and commit steps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    FileStore(String),
    Container(Service),
    KeysVolume,
    None,
}

/// The action of a step (ticket E4-06, step 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    CreateKey,
    WriteGeneratedFiles,
    Reload(Service),
    Restart(Service),
    Verify,
    DeleteMailboxData,
    DeleteKey,
    CommitState,
}

/// A step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Stable step name (used in logs, the journal and fault injection).
    pub name: String,
    pub target: Target,
    pub action: Action,
    pub data: String,
}

/// The plan: the ordered list of steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
}

// File paths that a change may write (from the apply sequence
// tables in reference/FORMAT.md).
pub const FILE_RELAY_DOMAINS: &str = "generated/postfix/relay_domains";
pub const FILE_TRANSPORT: &str = "generated/postfix/transport";
pub const FILE_RELAY_RECIPIENTS: &str = "generated/postfix/relay_recipients";
pub const FILE_SENDER_LOGIN: &str = "generated/postfix/sender_login";
pub const FILE_RECIPIENT_BCC: &str = "generated/postfix/recipient_bcc";
pub const FILE_VIRTUAL_MAILBOXES: &str = "generated/postfix/virtual_mailboxes";
pub const FILE_USERS: &str = "generated/dovecot/users";
pub const FILE_DKIM_KEYTABLE: &str = "generated/dkim/keytable";
pub const FILE_DKIM_SIGNINGTABLE: &str = "generated/dkim/signingtable";
pub const FILE_POSTFIX_SETTINGS: &str = "generated/postfix/settings.cf";

/// Build the plan from a change set.
pub fn build_plan(change_set: &ChangeSet) -> Plan {
    let mut items: Vec<(Step, Direction)> = Vec::new();

    // 1. The file steps: only the files that should change are
    //    written (the plan only lists the files that should
    //    change; the drift handling is decided in E4-07).
    for change in &change_set.changes {
        let direction = direction_of(change);
        for file in files_for_change(change) {
            let step = Step {
                name: format!("write:{}", file),
                target: Target::FileStore(file.to_string()),
                action: Action::WriteGeneratedFiles,
                data: file.to_string(),
            };
            items.push((step, direction));
        }
    }

    // 2. The key steps: create the key of a domain that is added;
    //    delete the key of a domain that is removed.
    for change in &change_set.changes {
        match change {
            Change::DomainAdded { domain } => {
                let step = Step {
                    name: format!("create-key:{}", domain),
                    target: Target::KeysVolume,
                    action: Action::CreateKey,
                    data: domain.clone(),
                };
                items.push((step, Direction::Add));
            }
            Change::DomainRemoved { domain } => {
                let step = Step {
                    name: format!("delete-key:{}", domain),
                    target: Target::KeysVolume,
                    action: Action::DeleteKey,
                    data: domain.clone(),
                };
                items.push((step, Direction::Remove));
            }
            _ => {}
        }
    }

    // 3. The mail-data deletion steps: one per removed mailbox.
    for change in &change_set.changes {
        if let Change::MailboxRemoved { domain, local_part } = change {
            let data = format!("{}:{}", domain, local_part);
            let step = Step {
                name: format!("delete-mailbox-data:{}", data),
                target: Target::Container(Service::Imap),
                action: Action::DeleteMailboxData,
                data,
            };
            items.push((step, Direction::Remove));
        }
    }

    // 4. The reloads and restarts: minimal, one per service that
    //    reads a changed file or setting.
    let mut needs_mta = false;
    let mut needs_imap = false;
    // The signer reads its tables at start-up only, so any change to
    // them needs a restart: an added domain (signer first, E2-09) and
    // also a removed or disabled one, which it would otherwise keep
    // loaded.
    let mut needs_dkim_restart = false;
    let mut signer_domain_added = false;
    for change in &change_set.changes {
        for file in files_for_change(change) {
            if file.starts_with("generated/postfix") {
                needs_mta = true;
            }
            if file.starts_with("generated/dkim") {
                needs_dkim_restart = true;
            }
            if file == FILE_USERS {
                needs_imap = true;
            }
        }
        match change {
            Change::DomainAdded { .. } => {
                needs_dkim_restart = true;
                signer_domain_added = true;
            }
            Change::SettingChanged {
                kind:
                    SettingKind::QueueLifetimeDays(_)
                    | SettingKind::SubmissionRateLimit(_)
                    | SettingKind::RecipientPolicy(_),
            } => needs_mta = true,
            _ => {}
        }
    }
    if needs_mta {
        let step = Step {
            name: "reload:mta".to_string(),
            target: Target::Container(Service::Mta),
            action: Action::Reload(Service::Mta),
            data: "mta".to_string(),
        };
        items.push((step, Direction::Add));
    }
    if needs_imap {
        let step = Step {
            name: "reload:imap".to_string(),
            target: Target::Container(Service::Imap),
            action: Action::Reload(Service::Imap),
            data: "imap".to_string(),
        };
        items.push((step, Direction::Add));
    }
    if needs_dkim_restart {
        let step = Step {
            name: "restart:dkim".to_string(),
            target: Target::Container(Service::Dkim),
            action: Action::Restart(Service::Dkim),
            data: "dkim".to_string(),
        };
        // An added domain: the signer before the mailboxes; otherwise
        // the signer entry goes last (E2-09 ordering rules).
        let direction = if signer_domain_added {
            Direction::Add
        } else {
            Direction::Remove
        };
        items.push((step, direction));
    }

    // 5. The verification steps: one per change (the plan lists
    //    what to verify and the expected result; it does not run
    //    them). The signer verification for a domain add also
    //    covers the restart.
    for (index, change) in change_set.changes.iter().enumerate() {
        let data = verify_data(change);
        let step = Step {
            name: if change_set.changes.len() > 1 {
                format!("verify:{}", index + 1)
            } else {
                "verify".to_string()
            },
            target: Target::None,
            action: Action::Verify,
            data,
        };
        items.push((step, Direction::Add));
    }

    // 6. The commit step: the state file is written last, as the
    //    commit point (ticket E4-06, ordering rule 5).
    if !change_set.changes.is_empty() {
        let step = Step {
            name: "commit".to_string(),
            target: Target::FileStore("state".to_string()),
            action: Action::CommitState,
            data: "the state file".to_string(),
        };
        items.push((step, Direction::Add));
    }

    // 7. Order the steps by the ordering rules (the sort is
    //    stable; the explicit ordering rules are checked by
    //    order::ordering_violations).
    items.sort_by(|a, b| {
        phase(a)
            .cmp(&phase(b))
            .then_with(|| a.0.name.cmp(&b.0.name))
    });
    Plan {
        steps: items.into_iter().map(|(step, _)| step).collect(),
    }
}

fn direction_of(change: &Change) -> Direction {
    match change {
        Change::DomainAdded { .. }
        | Change::CatchAllEnabled { .. }
        | Change::MailboxAdded { .. }
        | Change::MailboxPasswordChanged { .. } => Direction::Add,
        _ => Direction::Remove,
    }
}

// The files that a change writes (ticket E4-06, step 3: from the
// apply sequence tables).
fn files_for_change(change: &Change) -> Vec<&'static str> {
    match change {
        Change::DomainAdded { .. } | Change::DomainRemoved { .. } => vec![
            FILE_RELAY_DOMAINS,
            FILE_TRANSPORT,
            FILE_RELAY_RECIPIENTS,
            FILE_SENDER_LOGIN,
            FILE_DKIM_KEYTABLE,
            FILE_DKIM_SIGNINGTABLE,
        ],
        // Only enabled domains are signed, so the signer tables change too.
        Change::DomainEnabled { .. } => vec![
            FILE_RELAY_DOMAINS,
            FILE_TRANSPORT,
            FILE_RELAY_RECIPIENTS,
            FILE_SENDER_LOGIN,
            FILE_DKIM_KEYTABLE,
            FILE_DKIM_SIGNINGTABLE,
        ],
        // A catch-all domain accepts any recipient (PRD FR-3).
        Change::CatchAllEnabled { .. } | Change::CatchAllDisabled { .. } => vec![
            FILE_RECIPIENT_BCC,
            FILE_VIRTUAL_MAILBOXES,
            FILE_USERS,
            FILE_RELAY_RECIPIENTS,
        ],
        Change::MailboxAdded { .. } | Change::MailboxRemoved { .. } => vec![
            FILE_RECIPIENT_BCC,
            FILE_VIRTUAL_MAILBOXES,
            FILE_SENDER_LOGIN,
            FILE_USERS,
            // A listed mailbox, in the listed-only policy.
            FILE_RELAY_RECIPIENTS,
        ],
        // A password change only changes the users file.
        Change::MailboxPasswordChanged { .. } => vec![FILE_USERS],
        Change::SettingChanged {
            kind: SettingKind::MainAddress(_),
        } => vec![FILE_TRANSPORT],
        Change::SettingChanged {
            kind: SettingKind::RecipientPolicy(_),
        } => vec![FILE_RELAY_DOMAINS, FILE_RELAY_RECIPIENTS],
        // Applied in the mta container by apply-settings (ticket E4-11).
        Change::SettingChanged {
            kind:
                SettingKind::QueueLifetimeDays(_)
                | SettingKind::SubmissionRateLimit(_)
                | SettingKind::PublicHostname(_),
        } => vec![FILE_POSTFIX_SETTINGS],
    }
}

// The phase of a step for the ordering rules (ticket E4-06,
// ordering rules 1 and 2). For adds: key (0), signer (1),
// mail server and mailbox server files (2), reloads (3),
// verification (4), commit (5). For removes: the reverse for
// the files (mail files 0, signer entry 1), reloads (2),
// verification (3), commit (4), then the key files and the
// stored mail last (5).
fn phase(item: &(Step, Direction)) -> u32 {
    let (step, direction) = item;
    match (&step.action, direction) {
        (Action::CreateKey, Direction::Add) => 0,
        (Action::WriteGeneratedFiles, Direction::Add) if is_dkim_file(step) => 1,
        (Action::WriteGeneratedFiles, Direction::Add) => 2,
        (Action::WriteGeneratedFiles, Direction::Remove) if is_dkim_file(step) => 1,
        (Action::WriteGeneratedFiles, Direction::Remove) => 0,
        (Action::Reload(_), Direction::Add) => 3,
        (Action::Reload(_), Direction::Remove) => 2,
        (Action::Restart(Service::Dkim), Direction::Add) => 1,
        (Action::Restart(_), Direction::Add) => 3,
        (Action::Restart(_), Direction::Remove) => 2,
        (Action::Verify, Direction::Add) => 4,
        (Action::Verify, Direction::Remove) => 3,
        (Action::CommitState, Direction::Add) => 5,
        (Action::CommitState, Direction::Remove) => 4,
        (Action::DeleteKey, Direction::Remove) => 5,
        (Action::DeleteMailboxData, Direction::Remove) => 5,
        _ => 0,
    }
}

fn is_dkim_file(step: &Step) -> bool {
    matches!(&step.target, Target::FileStore(f) if f.contains("generated/dkim"))
}

fn verify_data(change: &Change) -> String {
    match change {
        Change::DomainAdded { domain } => format!(
            "dkim healthy after restart; startup log lists {domain}; postfix lookups for the domain files"
        ),
        Change::DomainRemoved { .. } => "postfix lookups for the domain files; the domain is not found".to_string(),
        Change::DomainEnabled { enabled, .. } => format!(
            "postfix lookups for the domain files; enabled = {enabled}"
        ),
        Change::CatchAllEnabled { domain } => format!(
            "recipient_bcc catch-all lookup for {domain}; virtual_mailboxes lookup"
        ),
        Change::CatchAllDisabled { domain } => format!(
            "recipient_bcc catch-all lookup for {domain}; not found"
        ),
        Change::MailboxAdded { domain, local_part } => format!(
            "postfix lookup for {local_part}@{domain} in recipient_bcc, virtual_mailboxes and sender_login; dovecot user for both names"
        ),
        Change::MailboxRemoved { domain, local_part } => format!(
            "postfix lookup for {local_part}@{domain} in recipient_bcc, virtual_mailboxes and sender_login; not found; dovecot user for both names"
        ),
        Change::MailboxPasswordChanged { domain, local_part } => format!(
            "doveadm auth test for {local_part}@{domain} with the new password; dovecot user for both names"
        ),
        Change::SettingChanged { kind } => match kind {
            SettingKind::MainAddress(_) => "transport lookup and postconf".to_string(),
            SettingKind::QueueLifetimeDays(_) => "postconf queue lifetime".to_string(),
            SettingKind::RecipientPolicy(_) => "postconf and relay_recipients lookup".to_string(),
            SettingKind::SubmissionRateLimit(_) => "postconf submission rate limit".to_string(),
            SettingKind::PublicHostname(_) => "postconf public hostname".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::check_ordering;
    use crate::apply::plan::testutil::{base_mail, base_settings, mailbox};
    use crate::state::{Domain, Mailbox};

    fn plan_for(old: crate::apply::plan::StateSet, new: crate::apply::plan::StateSet) -> Plan {
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        build_plan(&change_set)
    }

    fn state_with_mail(mail: crate::state::Mail) -> crate::apply::plan::StateSet {
        crate::apply::plan::StateSet {
            settings: base_settings(),
            mail,
        }
    }

    fn add_domain(
        mail: crate::state::Mail,
        domain: &str,
        boxes: Vec<Mailbox>,
    ) -> crate::state::Mail {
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

    fn has(plan: &Plan, name: &str) -> bool {
        plan.steps.iter().any(|s| s.name == name)
    }

    fn write_files(plan: &Plan) -> Vec<String> {
        plan.steps
            .iter()
            .filter(|s| matches!(s.action, Action::WriteGeneratedFiles))
            .map(|s| s.data.clone())
            .collect()
    }

    #[test]
    fn no_op_plan_is_empty() {
        let state = state_with_mail(base_mail());
        let plan = plan_for(state.clone(), state);
        assert!(plan.steps.is_empty());
        assert!(check_ordering(&plan).is_empty());
    }

    // K1: add a domain (new key, new config entry).
    #[test]
    fn k1_add_domain() {
        let old = state_with_mail(base_mail());
        let mail = add_domain(base_mail(), "third.test", vec![mailbox("carol")]);
        let new = state_with_mail(mail);
        let plan = plan_for(old, new);
        assert!(has(&plan, "create-key:third.test"));
        assert!(has(&plan, "write:generated/dkim/keytable"));
        assert!(has(&plan, "write:generated/dkim/signingtable"));
        assert!(has(&plan, "write:generated/postfix/relay_domains"));
        assert!(has(&plan, "write:generated/postfix/transport"));
        assert!(has(&plan, "write:generated/postfix/relay_recipients"));
        assert!(has(&plan, "write:generated/postfix/sender_login"));
        assert!(has(&plan, "restart:dkim"));
        assert!(has(&plan, "reload:mta"));
        assert!(has(&plan, "commit"));
        assert!(check_ordering(&plan).is_empty());
    }

    // K2: remove a domain.
    #[test]
    fn k2_remove_domain() {
        let mail = add_domain(base_mail(), "third.test", vec![mailbox("carol")]);
        let old = state_with_mail(mail);
        let new = state_with_mail(base_mail());
        let plan = plan_for(old, new);
        assert!(has(&plan, "delete-key:third.test"));
        assert!(has(&plan, "delete-mailbox-data:third.test:carol"));
        assert!(!has(&plan, "create-key:third.test"));
        // The signer reads its tables at start-up only: without a
        // restart it would keep the removed domain loaded.
        assert!(has(&plan, "restart:dkim"));
        assert!(check_ordering(&plan).is_empty());
    }

    // P1: add a new client domain (relay domain, transport entry).
    #[test]
    fn p1_add_domain_files() {
        let old = state_with_mail(base_mail());
        let mail = add_domain(base_mail(), "third.test", vec![]);
        let new = state_with_mail(mail);
        let plan = plan_for(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/relay_domains".to_string()));
        assert!(files.contains(&"generated/postfix/transport".to_string()));
        assert!(files.contains(&"generated/postfix/relay_recipients".to_string()));
        assert!(files.contains(&"generated/postfix/sender_login".to_string()));
    }

    // P3: add a mailbox.
    #[test]
    fn p3_add_mailbox_files() {
        let old = state_with_mail(base_mail());
        let mail = match base_mail().add_mailbox(
            &base_settings(),
            "client.test",
            Mailbox {
                local_part: "carol".to_string(),
                password_hash: "hash".to_string(),
            },
        ) {
            Ok(next) => next,
            Err(_) => panic!(),
        };
        let new = state_with_mail(mail);
        let plan = plan_for(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/recipient_bcc".to_string()));
        assert!(files.contains(&"generated/postfix/virtual_mailboxes".to_string()));
        assert!(files.contains(&"generated/postfix/sender_login".to_string()));
        assert!(files.contains(&"generated/dovecot/users".to_string()));
    }

    // P5: enable a catch-all.
    #[test]
    fn p5_catch_all_on_files() {
        let old = state_with_mail(base_mail());
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: true,
            mailboxes: vec![mailbox("alice"), mailbox("bob")],
        };
        let mail = crate::state::Mail {
            domains: vec![domain],
        };
        let new = state_with_mail(mail);
        let plan = plan_for(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/recipient_bcc".to_string()));
        assert!(files.contains(&"generated/postfix/virtual_mailboxes".to_string()));
        assert!(files.contains(&"generated/dovecot/users".to_string()));
    }

    // P8: queue lifetime change: only the settings file and the mta reload
    // (applied by apply-settings, ticket E4-11).
    #[test]
    fn p8_queue_lifetime_only_mta_reload() {
        let old = state_with_mail(base_mail());
        let mut new_settings = base_settings();
        new_settings.queue_lifetime_days = 50;
        let new = crate::apply::plan::StateSet {
            settings: new_settings,
            mail: base_mail(),
        };
        let plan = plan_for(old, new);
        assert_eq!(write_files(&plan), vec![FILE_POSTFIX_SETTINGS.to_string()]);
        assert!(has(&plan, "reload:mta"));
        assert!(!has(&plan, "reload:imap"));
        assert!(!has(&plan, "restart:dkim"));
    }

    // D2: mailbox password change: only the users file, and only
    // the imap reload (minimality).
    #[test]
    fn d2_password_change_minimality() {
        let old = state_with_mail(base_mail());
        let mail = match base_mail().change_mailbox_password(
            "client.test",
            "alice",
            "hash-new".to_string(),
        ) {
            Ok(next) => next,
            Err(_) => panic!(),
        };
        let new = state_with_mail(mail);
        let plan = plan_for(old, new);
        let files = write_files(&plan);
        assert_eq!(files, vec!["generated/dovecot/users".to_string()]);
        assert!(has(&plan, "reload:imap"));
        assert!(!has(&plan, "reload:mta"));
        assert!(!has(&plan, "restart:dkim"));
    }

    // Completeness: one verify per change.
    #[test]
    fn one_verify_per_change() {
        let old = state_with_mail(base_mail());
        let mail = add_domain(base_mail(), "third.test", vec![mailbox("carol")]);
        let new = state_with_mail(mail);
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        assert_eq!(change_set.changes.len(), 2);
        let plan = plan_for(old, new);
        let verify_count = plan
            .steps
            .iter()
            .filter(|s| matches!(s.action, Action::Verify))
            .count();
        assert_eq!(verify_count, 2);
    }

    // No side effect: the plan code does not use the control
    // layer, the files, the clock or randomness.
    #[test]
    fn plan_module_has_no_side_effect_dependencies() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/apply/plan");
        let files = ["change.rs", "mod.rs", "order.rs", "steps.rs", "summary.rs"];
        for file in files {
            let mut contents = std::fs::read_to_string(format!("{dir}/{file}"))
                .unwrap_or_else(|_| panic!("missing {file}"));
            // Only the non-test part of the module is scanned.
            if let Some(pos) = contents.find("#[cfg(test)]") {
                contents.truncate(pos);
            }
            for token in [
                "DockerControl",
                "std::path",
                "Instant",
                "SystemTime",
                "thread_rng",
                "rand::",
            ] {
                assert!(!contents.contains(token), "{file} contains {token}");
            }
        }
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;
    use crate::apply::plan::testutil::{base_mail, base_settings, mailbox};
    use crate::state::{Domain, Mailbox};

    fn plan_of(old: crate::apply::plan::StateSet, new: crate::apply::plan::StateSet) -> Plan {
        let change_set = crate::apply::plan::compute_change_set(&old, &new).unwrap();
        build_plan(&change_set)
    }

    fn state(mail: crate::state::Mail) -> crate::apply::plan::StateSet {
        crate::apply::plan::StateSet {
            settings: base_settings(),
            mail,
        }
    }

    fn write_files(plan: &Plan) -> Vec<String> {
        plan.steps
            .iter()
            .filter(|s| matches!(s.action, Action::WriteGeneratedFiles))
            .map(|s| s.data.clone())
            .collect()
    }

    fn add_domain(
        mail: crate::state::Mail,
        domain: &str,
        boxes: Vec<Mailbox>,
    ) -> crate::state::Mail {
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

    fn catch_all_mail() -> crate::state::Mail {
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: true,
            mailboxes: vec![mailbox("alice")],
        };
        crate::state::Mail {
            domains: vec![domain],
        }
    }

    // P2: remove a client domain: the relay domain, transport
    // and recipient files change.
    #[test]
    fn p2_remove_domain_files() {
        let old = state(add_domain(base_mail(), "third.test", vec![]));
        let new = state(base_mail());
        let plan = plan_of(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/relay_domains".to_string()));
        assert!(files.contains(&"generated/postfix/transport".to_string()));
        assert!(files.contains(&"generated/postfix/relay_recipients".to_string()));
        assert!(files.contains(&"generated/postfix/sender_login".to_string()));
    }

    // P4: remove a mailbox: the copy rule, virtual mailbox and
    // sender-login files change.
    #[test]
    fn p4_remove_mailbox_files() {
        let old = state(base_mail()); // alice, bob
        let new = state(match base_mail().remove_mailbox("client.test", "bob") {
            Ok(next) => next,
            Err(_) => panic!(),
        });
        let plan = plan_of(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/recipient_bcc".to_string()));
        assert!(files.contains(&"generated/postfix/virtual_mailboxes".to_string()));
        assert!(files.contains(&"generated/postfix/sender_login".to_string()));
        assert!(files.contains(&"generated/dovecot/users".to_string()));
    }

    // P6: disable a catch-all: the copy rule files change.
    #[test]
    fn p6_catch_all_off_files() {
        let old = state(catch_all_mail());
        let new = state(base_mail());
        let plan = plan_of(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/recipient_bcc".to_string()));
        assert!(files.contains(&"generated/postfix/virtual_mailboxes".to_string()));
        assert!(files.contains(&"generated/dovecot/users".to_string()));
    }

    // P7: switch the recipient policy: relay domain and
    // relay recipients change.
    #[test]
    fn p7_recipient_policy_files() {
        let old = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: base_mail(),
        };
        let mut settings = base_settings();
        settings.accept_any_recipient = true;
        let new = crate::apply::plan::StateSet {
            settings,
            mail: base_mail(),
        };
        let plan = plan_of(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/relay_domains".to_string()));
        assert!(files.contains(&"generated/postfix/relay_recipients".to_string()));
    }

    // P9: change the address of main: the transport file
    // changes.
    #[test]
    fn p9_main_address_file() {
        let old = crate::apply::plan::StateSet {
            settings: base_settings(),
            mail: base_mail(),
        };
        let mut settings = base_settings();
        settings.main = "mx2.example.test".to_string();
        let new = crate::apply::plan::StateSet {
            settings,
            mail: base_mail(),
        };
        let plan = plan_of(old, new);
        let files = write_files(&plan);
        assert!(files.contains(&"generated/postfix/transport".to_string()));
    }

    // P10: add several mailboxes in one change (bulk).
    #[test]
    fn p10_bulk_mailboxes() {
        let old = state(base_mail());
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![
                mailbox("alice"),
                mailbox("bob"),
                mailbox("carol"),
                mailbox("dave"),
            ],
        };
        let new = state(crate::state::Mail {
            domains: vec![domain],
        });
        let plan = plan_of(old, new);
        let files = write_files(&plan);
        for f in [
            "generated/postfix/recipient_bcc",
            "generated/postfix/virtual_mailboxes",
            "generated/postfix/sender_login",
            "generated/dovecot/users",
        ] {
            assert!(files.contains(&f.to_string()), "missing {f}");
        }
    }

    // D1: add a mailbox: the users file changes.
    #[test]
    fn d1_add_mailbox_users() {
        let old = state(base_mail());
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![mailbox("alice"), mailbox("bob"), mailbox("carol")],
        };
        let new = state(crate::state::Mail {
            domains: vec![domain],
        });
        let plan = plan_of(old, new);
        assert!(write_files(&plan).contains(&"generated/dovecot/users".to_string()));
    }

    // D4: add several mailboxes in one change (bulk).
    #[test]
    fn d4_bulk_mailboxes() {
        let old = state(base_mail());
        let domain = Domain {
            domain: "client.test".to_string(),
            enabled: true,
            catch_all: false,
            mailboxes: vec![
                mailbox("alice"),
                mailbox("bob"),
                mailbox("carol"),
                mailbox("dave"),
            ],
        };
        let new = state(crate::state::Mail {
            domains: vec![domain],
        });
        let plan = plan_of(old, new);
        assert!(write_files(&plan).contains(&"generated/dovecot/users".to_string()));
    }

    // K5: add several domains in one change (bulk).
    #[test]
    fn k5_bulk_domains() {
        let old = state(base_mail());
        let mail = add_domain(base_mail(), "third.test", vec![mailbox("carol")]);
        let mail = add_domain(mail, "fourth.test", vec![mailbox("dave")]);
        let new = state(mail);
        let plan = plan_of(old, new);
        assert!(plan.steps.iter().any(|s| s.name == "create-key:third.test"));
        assert!(plan
            .steps
            .iter()
            .any(|s| s.name == "create-key:fourth.test"));
    }
}
