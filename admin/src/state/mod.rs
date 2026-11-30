// State model and validation (Epic 4, ticket E4-02).
//
// The two state files, `settings.toml` and `mail.toml`, are the source of truth
// of the appliance (technical.md section 4.3). This module holds the in-memory
// model as typed values, the validation rules and the whole-state invariants.
// Part 1 of the ticket (pure code): no file I/O, no Docker, no network. Later
// parts of the ticket add reading, writing and the operations on top.

// Part 1 exposes the model and validators as plain code for the tests and for
// the upcoming parts (reading, writing, operations); they are consumed by those
// parts, not yet by the running service.
#![allow(dead_code)]

use thiserror::Error;

/// Schema version of the state files produced by this version of the product.
/// The loader refuses any version it does not know (ticket E4-02, part 2).
pub const SCHEMA_VERSION: u32 = 1;

/// Maximum number of domains the interface must handle (epic open decisions,
/// E4-01: "Maximum sizes ... proposed target: 20 domains and 1000 mailboxes").
pub const MAX_DOMAINS: usize = 20;

/// Maximum number of mailboxes (including the catch-all, when enabled) the
/// interface must handle (same epic open decision).
pub const MAX_MAILBOXES: usize = 1000;

/// Maximum length of a DNS name in characters (RFC 1035 full name limit).
pub const MAX_NAME_LENGTH: usize = 253;

/// Maximum length of a DNS label (RFC 1035).
pub const MAX_LABEL_LENGTH: usize = 63;

/// Maximum length of a mailbox local part in characters.
pub const MAX_LOCAL_PART_LENGTH: usize = 64;

/// Error type of the state model and validation (ticket E4-02).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StateError {
    #[error("invalid state: unknown schema version {version}")]
    UnknownSchemaVersion { version: u32 },

    #[error("invalid state: queue_lifetime_days must be between 1 and 36500, got {got}")]
    InvalidQueueLifetimeDays { got: u32 },

    #[error(
        "invalid state: submission_rate_limit must be a positive number of seconds, got {got}"
    )]
    InvalidSubmissionRateLimit { got: u32 },

    #[error("invalid state: admin password hash must not be empty")]
    InvalidAdminPasswordHash,

    #[error("invalid state: public hostname {value:?} is not a valid host name")]
    InvalidPublicHostname { value: String },

    #[error("invalid state: main address {value:?} is not a valid host name")]
    InvalidMainAddress { value: String },

    #[error("invalid state: internal domain L {value:?} is not a valid domain name")]
    InvalidInternalDomain { value: String },

    #[error("invalid state: DKIM selector {value:?} is not a valid DNS label")]
    InvalidDkimSelector { value: String },

    #[error("invalid state: domain {domain:?} is invalid: {reason}")]
    InvalidDomain { domain: String, reason: String },

    #[error("invalid state: mailbox {mailbox:?} in domain {domain:?} is invalid: {reason}")]
    InvalidMailbox {
        mailbox: String,
        domain: String,
        reason: String,
    },

    #[error("invalid state: duplicate mailbox {mailbox:?} in domain {domain:?}")]
    DuplicateMailbox { mailbox: String, domain: String },

    #[error("invalid state: domain {domain:?} must not equal the internal domain L {l}")]
    DomainEqualsInternal { domain: String, l: String },

    #[error("invalid state: domain {domain:?} must not end with the reserved suffix .invalid")]
    DomainInvalidSuffix { domain: String },

    #[error(
        "invalid state: domain {domain:?} must not equal the appliance public hostname {host}"
    )]
    DomainEqualsPublicHostname { domain: String, host: String },

    #[error("invalid state: too many domains configured (limit {limit})")]
    TooManyDomains { limit: usize },

    #[error("invalid state: too many mailboxes configured (limit {limit})")]
    TooManyMailboxes { limit: usize },
}

/// Appliance settings (source of truth: `settings.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub schema_version: u32,
    pub public_hostname: String,
    pub main: String,
    pub l_name: String,
    pub queue_lifetime_days: u32,
    pub accept_any_recipient: bool,
    pub dkim_selector: String,
    pub submission_rate_limit: u32,
    pub admin_password_hash: String,
}

impl Settings {
    /// Validate the settings as a whole (ticket E4-02, part 1).
    pub fn validate(&self) -> Result<(), StateError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(StateError::UnknownSchemaVersion {
                version: self.schema_version,
            });
        }
        if self.queue_lifetime_days == 0 || self.queue_lifetime_days > 36500 {
            return Err(StateError::InvalidQueueLifetimeDays {
                got: self.queue_lifetime_days,
            });
        }
        if self.submission_rate_limit == 0 {
            return Err(StateError::InvalidSubmissionRateLimit {
                got: self.submission_rate_limit,
            });
        }
        if self.admin_password_hash.trim().is_empty() {
            return Err(StateError::InvalidAdminPasswordHash);
        }
        if !is_valid_host_name(&self.public_hostname) {
            return Err(StateError::InvalidPublicHostname {
                value: self.public_hostname.clone(),
            });
        }
        if !is_valid_host_name(&self.main) {
            return Err(StateError::InvalidMainAddress {
                value: self.main.clone(),
            });
        }
        if !is_valid_domain_name(&self.l_name) {
            return Err(StateError::InvalidInternalDomain {
                value: self.l_name.clone(),
            });
        }
        if !is_valid_dkim_selector(&self.dkim_selector) {
            return Err(StateError::InvalidDkimSelector {
                value: self.dkim_selector.clone(),
            });
        }
        Ok(())
    }
}

/// Mail state (source of truth: `mail.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mail {
    pub domains: Vec<Domain>,
}

impl Mail {
    /// Validate the mail state as a whole against the settings (ticket E4-02,
    /// invariants of a whole state).
    pub fn validate(&self, settings: &Settings) -> Result<(), StateError> {
        if self.domains.len() > MAX_DOMAINS {
            return Err(StateError::TooManyDomains { limit: MAX_DOMAINS });
        }
        self.domains
            .iter()
            .try_for_each(|domain| domain.validate(settings))
            .map(|_| ())
    }
}

/// One domain of the mail state, with its enabled flag, catch-all flag and the
/// mailboxes configured for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    pub domain: String,
    pub enabled: bool,
    pub catch_all: bool,
    pub mailboxes: Vec<Mailbox>,
}

impl Domain {
    /// Validate one domain and its mailboxes (ticket E4-02, part 1).
    pub fn validate(&self, settings: &Settings) -> Result<(), StateError> {
        if !is_valid_domain_name(&self.domain) {
            return Err(StateError::InvalidDomain {
                domain: self.domain.clone(),
                reason: "not a valid lowercase ASCII domain name".to_string(),
            });
        }
        if self.domain == settings.l_name {
            return Err(StateError::DomainEqualsInternal {
                domain: self.domain.clone(),
                l: settings.l_name.clone(),
            });
        }
        if self.domain.ends_with(".invalid") {
            return Err(StateError::DomainInvalidSuffix {
                domain: self.domain.clone(),
            });
        }
        if self.domain == settings.public_hostname {
            return Err(StateError::DomainEqualsPublicHostname {
                domain: self.domain.clone(),
                host: settings.public_hostname.clone(),
            });
        }
        if self.mailboxes.len() > MAX_MAILBOXES {
            return Err(StateError::TooManyMailboxes {
                limit: MAX_MAILBOXES,
            });
        }
        let mut seen_local_parts: Vec<String> = Vec::new();
        for mailbox in &self.mailboxes {
            if !is_valid_local_part(&mailbox.local_part) {
                return Err(StateError::InvalidMailbox {
                    mailbox: mailbox.local_part.clone(),
                    domain: self.domain.clone(),
                    reason: "not a valid mailbox local part".to_string(),
                });
            }
            if mailbox.local_part == CATCH_ALL_LOCAL_PART && !self.catch_all {
                return Err(StateError::InvalidMailbox {
                    mailbox: mailbox.local_part.clone(),
                    domain: self.domain.clone(),
                    reason: "reserved catch-all local part is only allowed when the catch-all is enabled".to_string(),
                });
            }
            let key = mailbox.local_part.to_lowercase();
            if seen_local_parts.iter().any(|s| *s == key) {
                return Err(StateError::DuplicateMailbox {
                    mailbox: mailbox.local_part.clone(),
                    domain: self.domain.clone(),
                });
            }
            seen_local_parts.push(key);
        }
        Ok(())
    }
}

/// One mailbox of a domain, with its (opaque) password hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub local_part: String,
    pub password_hash: String,
}

/// The reserved local part used for the catch-all mailbox (technical.md section
/// 3.2 / E1-10).
pub const CATCH_ALL_LOCAL_PART: &str = "_catchall";

/// Validate a host name (ticket E4-02, part 1): ASCII only, lower-case, labels of
/// alphanumerics and hyphens, no leading/trailing hyphen in a label, label and
/// total length limits, at least one label.
pub fn is_valid_host_name(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_NAME_LENGTH || !value.is_ascii() {
        return false;
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
    {
        return false;
    }
    if value.starts_with('-') || value.ends_with('-') {
        return false;
    }
    let labels: Vec<&str> = value.split('.').collect();
    labels.iter().all(|label| {
        (1..=MAX_LABEL_LENGTH).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
    })
}

/// Validate a domain name (ticket E4-02, part 1): a host name with at least two
/// labels, ASCII only, lower-case, no leading/trailing hyphen in a label, label
/// and total length limits.
pub fn is_valid_domain_name(value: &str) -> bool {
    if !is_valid_host_name(value) {
        return false;
    }
    value.split('.').count() >= 2
}

/// Validate a DKIM selector (ticket E4-02, part 1; Epic 2 / FORMAT.md): DNS label
/// rules, 1-63 characters, alphanumeric plus hyphen, not starting or ending with a
/// hyphen; no dot, no underscore at the start.
pub fn is_valid_dkim_selector(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_LABEL_LENGTH {
        return false;
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return false;
    }
    !value.starts_with('-') && !value.ends_with('-')
}

/// Validate a mailbox local part (ticket E4-02, part 1): documented character
/// set, no `^`/`@`, no spaces or quotes, no leading/trailing dot, no doubled dot,
/// length limit; upper-case must be given in lower-case ASCII form.
pub fn is_valid_local_part(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_LOCAL_PART_LENGTH || !value.is_ascii() {
        return false;
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
    {
        return false;
    }
    if value.starts_with('.') || value.ends_with('.') {
        return false;
    }
    if value.contains("..") {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_settings() -> Settings {
        Settings {
            schema_version: SCHEMA_VERSION,
            public_hostname: "backup.client.test".to_string(),
            main: "main".to_string(),
            l_name: "copies.invalid".to_string(),
            queue_lifetime_days: 100,
            accept_any_recipient: true,
            dkim_selector: "contingency".to_string(),
            submission_rate_limit: 1,
            admin_password_hash: "$6$somehash".to_string(),
        }
    }

    fn valid_mail() -> Mail {
        Mail {
            domains: vec![Domain {
                domain: "client.test".to_string(),
                enabled: true,
                catch_all: true,
                mailboxes: vec![
                    Mailbox {
                        local_part: "alice".to_string(),
                        password_hash: "$6$alice".to_string(),
                    },
                    Mailbox {
                        local_part: "bob".to_string(),
                        password_hash: "$6$bob".to_string(),
                    },
                    Mailbox {
                        local_part: CATCH_ALL_LOCAL_PART.to_string(),
                        password_hash: "$6$catchall".to_string(),
                    },
                ],
            }],
        }
    }

    #[test]
    fn valid_settings_pass() {
        assert!(valid_settings().validate().is_ok());
    }

    #[test]
    fn settings_rejects_unknown_schema_version() {
        let mut settings = valid_settings();
        settings.schema_version = 2;
        assert_eq!(
            settings.validate().unwrap_err(),
            StateError::UnknownSchemaVersion { version: 2 }
        );
    }

    #[test]
    fn settings_rejects_invalid_numbers() {
        let mut settings = valid_settings();
        settings.queue_lifetime_days = 0;
        assert!(settings.validate().is_err());
        settings = valid_settings();
        settings.queue_lifetime_days = 36501;
        assert!(settings.validate().is_err());
        settings = valid_settings();
        settings.submission_rate_limit = 0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn settings_reject_absurdly_long_queue_lifetime() {
        let mut settings = valid_settings();
        settings.queue_lifetime_days = 3_600_000;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn settings_reject_empty_admin_password_hash() {
        let mut settings = valid_settings();
        settings.admin_password_hash = "  ".to_string();
        assert!(settings.validate().is_err());
    }

    #[test]
    fn settings_reject_invalid_public_hostname() {
        let mut settings = valid_settings();
        settings.public_hostname = "Backup.Client.Test".to_string();
        assert!(settings.validate().is_err());
        settings = valid_settings();
        settings.public_hostname = "backup..client.test".to_string();
        assert!(settings.validate().is_err());
    }

    #[test]
    fn settings_accept_main_single_label_host_name() {
        // `main` is a host name, not necessarily a multi-label domain name.
        let settings = valid_settings();
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn settings_reject_invalid_dkim_selector() {
        let mut settings = valid_settings();
        settings.dkim_selector = "con_tingency".to_string();
        assert!(settings.validate().is_err());
        settings = valid_settings();
        settings.dkim_selector = "-contingency".to_string();
        assert!(settings.validate().is_err());
    }

    #[test]
    fn valid_mail_passes() {
        assert!(valid_mail().validate(&valid_settings()).is_ok());
    }

    #[test]
    fn mail_rejects_domain_equal_to_internal_domain() {
        let settings = valid_settings();
        let mut mail = valid_mail();
        mail.domains[0].domain = settings.l_name.clone();
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn mail_rejects_domain_with_invalid_suffix() {
        let settings = valid_settings();
        let mut mail = valid_mail();
        mail.domains[0].domain = "client.invalid".to_string();
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn mail_rejects_domain_equal_to_public_hostname() {
        let settings = valid_settings();
        let mut mail = valid_mail();
        mail.domains[0].domain = settings.public_hostname.clone();
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn mail_rejects_duplicate_mailboxes_case_insensitive() {
        let settings = valid_settings();
        let mut mail = valid_mail();
        mail.domains[0].mailboxes.push(Mailbox {
            local_part: "ALICE".to_string(),
            password_hash: "$6$alice2".to_string(),
        });
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn mail_rejects_reserved_catch_all_when_disabled() {
        let settings = valid_settings();
        let mut mail = valid_mail();
        mail.domains[0].catch_all = false;
        mail.domains[0].mailboxes.clear();
        mail.domains[0].mailboxes.push(Mailbox {
            local_part: CATCH_ALL_LOCAL_PART.to_string(),
            password_hash: "$6$x".to_string(),
        });
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn domain_name_rules() {
        assert!(is_valid_domain_name("client.test"));
        assert!(is_valid_domain_name("a-b.example.com"));
        assert!(!is_valid_domain_name("client")); // single label is not a domain
        assert!(!is_valid_domain_name("Client.Test")); // uppercase rejected
        assert!(!is_valid_domain_name("-client.test")); // leading hyphen
        assert!(!is_valid_domain_name("client-.test")); // trailing hyphen
        assert!(!is_valid_domain_name("client..test")); // doubled dot
        assert!(!is_valid_domain_name("client.test/../evil")); // path-like
        assert!(!is_valid_domain_name("client;test")); // injection
        assert!(!is_valid_domain_name("$(cmd).test")); // shell injection
        assert!(!is_valid_domain_name("ünicode.test")); // non-ASCII
        assert!(!is_valid_domain_name("client.test ")); // whitespace
    }

    #[test]
    fn host_name_rules() {
        assert!(is_valid_host_name("main"));
        assert!(is_valid_host_name("backup.client.test"));
        assert!(!is_valid_host_name(""));
        assert!(!is_valid_host_name("-main"));
        assert!(!is_valid_host_name("main-"));
        assert!(!is_valid_host_name("mai n"));
    }

    #[test]
    fn local_part_rules() {
        assert!(is_valid_local_part("alice"));
        assert!(is_valid_local_part("a-b_c.d"));
        assert!(!is_valid_local_part("alice^client.test"));
        assert!(!is_valid_local_part("ali@ce"));
        assert!(!is_valid_local_part(".alice"));
        assert!(!is_valid_local_part("alice."));
        assert!(!is_valid_local_part("al..ice"));
        assert!(!is_valid_local_part("ali ce"));
        assert!(!is_valid_local_part("ALI")); // upper-case rejected
        assert!(!is_valid_local_part(&"a".repeat(65)));
    }
}
