// Test helpers for the plan tests (ticket E4-06, step 8).

use crate::apply::plan::StateSet;
use crate::state::{Domain, Mail, Mailbox, Settings};

pub fn base_settings() -> Settings {
    Settings {
        schema_version: 1,
        public_hostname: "mail.example.test".to_string(),
        main: "mx.example.test".to_string(),
        l_name: "internal.invalid".to_string(),
        queue_lifetime_days: 100,
        accept_any_recipient: false,
        dkim_selector: "sel1".to_string(),
        submission_rate_limit: 10,
        admin_password_hash: "hash-admin".to_string(),
    }
}

pub fn mailbox(local_part: &str) -> Mailbox {
    Mailbox {
        local_part: local_part.to_string(),
        password_hash: format!("hash-{local_part}"),
    }
}

pub fn base_mail() -> Mail {
    let domain = Domain {
        domain: "client.test".to_string(),
        enabled: true,
        catch_all: false,
        mailboxes: vec![mailbox("alice"), mailbox("bob")],
    };
    Mail {
        domains: vec![domain],
    }
}

/// A base valid state (settings + one domain with two mailboxes).
pub fn base_state() -> StateSet {
    StateSet {
        settings: base_settings(),
        mail: base_mail(),
    }
}

/// A deterministic pseudo-random generator (no external
/// dependencies; the property tests are deterministic).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A random pair of valid states: the new state is derived
/// from the base state by a random sequence of operations.
pub fn random_pair() -> (StateSet, StateSet) {
    let mut rng = Rng::new(0x1234_5678_9abc_def0u64);
    let old = base_state();
    let mut new = old.clone();
    let operations = 1 + rng.below(3) as usize;
    for _ in 0..operations {
        let op = rng.below(5);
        let settings = new.settings.clone();
        let domain_name = new.mail.domains.first().map(|d| d.domain.clone());
        match op {
            0 => {
                // add a new domain with one mailbox
                let name = match rng.below(4) {
                    0 => "third.test",
                    1 => "fourth.test",
                    _ => "fifth.test",
                };
                if !new.mail.domains.iter().any(|d| d.domain == name) {
                    let domain = Domain {
                        domain: name.to_string(),
                        enabled: true,
                        catch_all: false,
                        mailboxes: vec![mailbox("carol")],
                    };
                    if let Ok(next) = new.mail.add_domain(&settings, domain) {
                        new.mail = next;
                    }
                }
            }
            1 => {
                // remove a random domain
                if let Some(domain) = domain_name {
                    if let Ok(next) = new.mail.remove_domain(&domain) {
                        new.mail = next;
                    }
                }
            }
            2 => {
                // add a mailbox to a random domain
                if let Some(domain) = domain_name {
                    let name = format!("user{}", rng.below(1000));
                    if !new
                        .mail
                        .domains
                        .iter()
                        .flat_map(|d| d.mailboxes.iter())
                        .any(|m| m.local_part == name)
                    {
                        if let Ok(next) = new.mail.add_mailbox(
                            &settings,
                            &domain,
                            Mailbox {
                                local_part: name.clone(),
                                password_hash: "hash-new".to_string(),
                            },
                        ) {
                            new.mail = next;
                        }
                    }
                }
            }
            3 => {
                // change a mailbox password
                if let (Some(domain), Some(mailbox)) = (
                    new.mail.domains.first().map(|d| d.domain.clone()),
                    new.mail
                        .domains
                        .first()
                        .and_then(|d| d.mailboxes.first().map(|m| m.local_part.clone())),
                ) {
                    if let Ok(next) =
                        new.mail
                            .change_mailbox_password(&domain, &mailbox, "hash-new".to_string())
                    {
                        new.mail = next;
                    }
                }
            }
            _ => {
                // change the queue lifetime
                new.settings.queue_lifetime_days = 50;
            }
        }
    }
    (
        old,
        StateSet {
            settings: new.settings,
            mail: new.mail,
        },
    )
}
