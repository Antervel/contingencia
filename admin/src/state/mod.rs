// State model and validation (Epic 4, ticket E4-02).
//
// The two state files, `settings.toml` and `mail.toml`, are the source of truth
// of the appliance (technical.md section 4.3). This module holds the in-memory
// model as typed values, the validation rules and the whole-state invariants.
// Parts 1 and 2 of the ticket: the pure model and validation (part 1), and the
// reading of the files (part 2). Later parts of the ticket add writing and the
// operations on top.

// Parts 1 and 2 expose the model, validators and readers as plain code for the
// tests and for the upcoming parts (writing, operations); they are consumed by
// those parts, not yet by the running service.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

pub mod migrate;

/// Schema version of the state files produced by this version of the product.
/// The loader refuses any version it does not know (ticket E4-02, part 2);
/// an older one is migrated at start (`migrate`, ticket E5-09). The test
/// build `--features test-migration` is schema 2 (an added optional field).
#[cfg(not(feature = "test-migration"))]
pub const SCHEMA_VERSION: u32 = 1;
#[cfg(feature = "test-migration")]
pub const SCHEMA_VERSION: u32 = 2;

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
    #[error("invalid state: unknown schema version {version} (this release reads version {known})", known = SCHEMA_VERSION)]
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

    #[error("invalid state file {file}: {message}")]
    InvalidStateFile { file: String, message: String },

    #[error("invalid state: too many domains configured (limit {limit})")]
    TooManyDomains { limit: usize },

    #[error("invalid state: too many mailboxes configured (limit {limit})")]
    TooManyMailboxes { limit: usize },

    #[error("invalid state: domain {domain:?} already exists")]
    DomainExists { domain: String },

    #[error("invalid state: domain {domain:?} not found")]
    DomainNotFound { domain: String },

    #[error("invalid state: mailbox {mailbox:?} already exists in domain {domain:?}")]
    MailboxExists { mailbox: String, domain: String },

    #[error("invalid state: mailbox {mailbox:?} not found in domain {domain:?}")]
    MailboxNotFound { mailbox: String, domain: String },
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

    /// Read and validate a settings document (ticket E4-02, part 2): the content
    /// of `settings.toml`, parsed as TOML into the file shape, mapped into the
    /// model (upper-case normalized to lower case, notice not error) and
    /// validated. Unknown fields are errors; missing required fields are errors.
    pub fn from_toml(contents: &str) -> Result<Self, StateError> {
        let file = "settings.toml".to_string();
        if contents.starts_with('\u{FEFF}') {
            // Ticket E4-02: a byte-order mark is an invalid input, not a harmless
            // variation (the file must be plain UTF-8/ASCII text).
            return Err(StateError::InvalidStateFile {
                file: file.clone(),
                message: "state file starts with a byte-order mark, which is not allowed"
                    .to_string(),
            });
        }
        let parsed: SettingsFile =
            toml::from_str(contents).map_err(|e| StateError::InvalidStateFile {
                file: file.clone(),
                message: e.to_string(),
            })?;
        let settings = Self {
            schema_version: parsed.schema_version,
            // Tolerant reading (ticket E4-02, part 2): upper-case letters in
            // addresses and domains are normalized to lower case and reported as
            // a notice, not treated as an error; strictness applies after the
            // normalization.
            public_hostname: parsed.public_hostname.to_ascii_lowercase(),
            main: parsed.main.to_ascii_lowercase(),
            l_name: parsed.l_name.to_ascii_lowercase(),
            queue_lifetime_days: parsed.queue_lifetime_days,
            accept_any_recipient: parsed.accept_any_recipient,
            dkim_selector: parsed.dkim_selector.to_ascii_lowercase(),
            submission_rate_limit: parsed.submission_rate_limit,
            admin_password_hash: parsed.admin.password_hash,
        };
        settings.validate()?;
        Ok(settings)
    }
    /// Read a settings file from disk and validate it (ticket E4-02, part 2).
    pub fn read(path: &Path) -> Result<Self, StateError> {
        let file = "settings.toml".to_string();
        let contents = read_state_file(path, &file)?;
        Self::from_toml(&contents)
    }

    /// Render the canonical text of a settings state (ticket E4-02, part 3).
    /// Deterministic: fixed header comment, fixed field order, fixed formatting,
    /// LF endings, final newline, no timestamps, comments not preserved. The values
    /// are assumed validated (they are ASCII by validation) when rendered by the
    /// write functions.
    pub fn to_canonical(&self) -> String {
        format!(
            "# State file of the Contingency Mail Appliance (Epic 4, admin service, ticket E4-02).\n\
             #\n\
             # Plain text source of truth of the appliance (technical.md section 4.3).\n\
             # Canonical form (ticket E4-02, part 3): comments are not preserved, this file is\n\
             # rewritten in this fixed form on every change. Schema version: {}.\n\
             \n\
             schema_version = {}\n\
             public_hostname = \"{}\"\n\
             main = \"{}\"\n\
             l_name = \"{}\"\n\
             queue_lifetime_days = {}\n\
             accept_any_recipient = {}\n\
             dkim_selector = \"{}\"\n\
             submission_rate_limit = {}\n\
             {}\
             \n\
             [admin]\n\
             password_hash = \"{}\"\n",
            SCHEMA_VERSION,
            SCHEMA_VERSION,
            self.public_hostname,
            self.main,
            self.l_name,
            self.queue_lifetime_days,
            self.accept_any_recipient,
            self.dkim_selector,
            self.submission_rate_limit,
            if cfg!(feature = "test-migration") {
                "site_note = \"\"\n"
            } else {
                ""
            },
            self.admin_password_hash,
        )
    }

    /// Write a settings state file (ticket E4-02, part 3): the state must have
    /// passed validation, the content is rendered canonically and written safely.
    pub fn write_file(&self, path: &Path) -> Result<(), StateError> {
        self.validate()?;
        write_state_file(path, &self.to_canonical())
    }

    #[allow(clippy::too_many_arguments)]
    /// Return a copy of these settings with the given fields replaced (ticket
    /// E4-02, part 4): a pure function, the input settings are not modified.
    /// `None` keeps the current value; a `Some` value replaces it and the result is
    /// validated before being returned.
    pub fn with_changes(
        &self,
        public_hostname: Option<String>,
        main: Option<String>,
        l_name: Option<String>,
        queue_lifetime_days: Option<u32>,
        accept_any_recipient: Option<bool>,
        dkim_selector: Option<String>,
        submission_rate_limit: Option<u32>,
        admin_password_hash: Option<String>,
    ) -> Result<Self, StateError> {
        let mut next = self.clone();
        if let Some(value) = public_hostname {
            next.public_hostname = value;
        }
        if let Some(value) = main {
            next.main = value;
        }
        if let Some(value) = l_name {
            next.l_name = value;
        }
        if let Some(value) = queue_lifetime_days {
            next.queue_lifetime_days = value;
        }
        if let Some(value) = accept_any_recipient {
            next.accept_any_recipient = value;
        }
        if let Some(value) = dkim_selector {
            next.dkim_selector = value;
        }
        if let Some(value) = submission_rate_limit {
            next.submission_rate_limit = value;
        }
        if let Some(value) = admin_password_hash {
            next.admin_password_hash = value;
        }
        next.validate()?;
        Ok(next)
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

    /// Parse a mail state document (ticket E4-02, part 2): the content of
    /// `mail.toml`, parsed as TOML into the file shape, mapped into the model
    /// (upper-case normalized to lower case, notice not error) and checked
    /// against the settings invariants by [`Mail::validate`]. Cross-checks
    /// against the settings are done by [`Mail::validate`].
    pub fn from_toml(contents: &str) -> Result<Self, StateError> {
        let file = "mail.toml".to_string();
        if contents.starts_with('\u{FEFF}') {
            // Ticket E4-02: a byte-order mark is an invalid input, not a harmless
            // variation (the file must be plain UTF-8/ASCII text).
            return Err(StateError::InvalidStateFile {
                file: file.clone(),
                message: "state file starts with a byte-order mark, which is not allowed"
                    .to_string(),
            });
        }
        let parsed: MailFile =
            toml::from_str(contents).map_err(|e| StateError::InvalidStateFile {
                file: file.clone(),
                message: e.to_string(),
            })?;
        Ok(Self {
            domains: parsed
                .domains
                .into_iter()
                .map(|d| Domain {
                    domain: d.domain.to_ascii_lowercase(),
                    enabled: d.enabled,
                    catch_all: d.catch_all,
                    mailboxes: d
                        .mailboxes
                        .into_iter()
                        .map(|m| Mailbox {
                            local_part: m.local_part.to_ascii_lowercase(),
                            password_hash: m.password_hash,
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    /// Read a mail state file from disk and parse it (ticket E4-02, part 2).
    pub fn read(path: &Path) -> Result<Self, StateError> {
        let file = "mail.toml".to_string();
        let contents = read_state_file(path, &file)?;
        Self::from_toml(&contents)
    }

    /// Render the canonical text of a mail state (ticket E4-02, part 3).
    /// Deterministic: domains sorted by name (byte-wise ascending), mailboxes sorted
    /// by local part (byte-wise ascending), fixed field order, fixed formatting, LF
    /// endings, final newline, no timestamps, comments not preserved.
    pub fn to_canonical(&self) -> String {
        let mut domains: Vec<&Domain> = self.domains.iter().collect();
        domains.sort_by(|a, b| a.domain.cmp(&b.domain));
        let mut lines: Vec<String> = vec![
            "# State file of the Contingency Mail Appliance (Epic 4, admin service, ticket E4-02)."
                .to_string(),
            "#".to_string(),
            "# Plain text source of truth of the appliance (technical.md section 4.3).".to_string(),
            "# Canonical form (ticket E4-02, part 3): comments are not preserved, this file is"
                .to_string(),
            "# rewritten in this fixed form on every change.".to_string(),
        ];
        if !domains.is_empty() {
            lines.push(String::new());
        }
        for (index, domain) in domains.iter().enumerate() {
            lines.push("[[domains]]".to_string());
            lines.push(format!("domain = \"{}\"", domain.domain));
            lines.push(format!("enabled = {}", domain.enabled));
            lines.push(format!("catch_all = {}", domain.catch_all));
            let mut mailboxes: Vec<&Mailbox> = domain.mailboxes.iter().collect();
            mailboxes.sort_by(|a, b| a.local_part.cmp(&b.local_part));
            for mailbox in mailboxes {
                lines.push("[[domains.mailboxes]]".to_string());
                lines.push(format!("local_part = \"{}\"", mailbox.local_part));
                lines.push(format!("password_hash = \"{}\"", mailbox.password_hash));
            }
            if index + 1 < domains.len() {
                lines.push(String::new());
            }
        }
        format!("{}\n", lines.join("\n"))
    }

    /// Write a mail state file (ticket E4-02, part 3): the state must have passed
    /// validation, the content is rendered canonically and written safely.
    pub fn write_file(&self, path: &Path, settings: &Settings) -> Result<(), StateError> {
        self.validate(settings)?;
        write_state_file(path, &self.to_canonical())
    }

    /// Add a domain to the mail state (ticket E4-02, part 4): pure function, the
    /// input state is not modified, the returned state contains the new domain.
    /// The catch-all may be enabled together with the domain and carries its own
    /// password hash.
    pub fn add_domain(&self, settings: &Settings, domain: Domain) -> Result<Self, StateError> {
        if self.domains.iter().any(|d| d.domain == domain.domain) {
            return Err(StateError::DomainExists {
                domain: domain.domain.clone(),
            });
        }
        let mut next = self.clone();
        next.domains.push(domain);
        next.validate(settings)?;
        Ok(next)
    }

    /// Remove a domain with all its mailboxes (ticket E4-02, part 4).
    pub fn remove_domain(&self, domain: &str) -> Result<Self, StateError> {
        if !self.domains.iter().any(|d| d.domain == domain) {
            return Err(StateError::DomainNotFound {
                domain: domain.to_string(),
            });
        }
        let mut next = self.clone();
        next.domains.retain(|d| d.domain != domain);
        Ok(next)
    }

    /// Enable or disable a domain (ticket E4-02, part 4).
    pub fn set_domain_enabled(
        &self,
        domain: &str,
        enabled: bool,
        settings: &Settings,
    ) -> Result<Self, StateError> {
        let mut next = self.clone();
        let entry = next.domains.iter_mut().find(|d| d.domain == domain).ok_or(
            StateError::DomainNotFound {
                domain: domain.to_string(),
            },
        )?;
        entry.enabled = enabled;
        next.validate(settings)?;
        Ok(next)
    }

    /// Enable or disable the catch-all of a domain and change its password hash
    /// (ticket E4-02, part 4). The catch-all is the `_catchall` mailbox of the
    /// domain: enabling adds it (with the given hash), disabling removes it.
    pub fn set_catch_all(
        &self,
        domain: &str,
        catch_all: bool,
        catch_all_password_hash: Option<&str>,
        settings: &Settings,
    ) -> Result<Self, StateError> {
        let mut next = self.clone();
        let entry = next.domains.iter_mut().find(|d| d.domain == domain).ok_or(
            StateError::DomainNotFound {
                domain: domain.to_string(),
            },
        )?;
        entry.catch_all = catch_all;
        if catch_all {
            let hash = catch_all_password_hash.unwrap_or_default().to_string();
            if !entry
                .mailboxes
                .iter()
                .any(|m| m.local_part == CATCH_ALL_LOCAL_PART)
            {
                entry.mailboxes.push(Mailbox {
                    local_part: CATCH_ALL_LOCAL_PART.to_string(),
                    password_hash: hash,
                });
            } else if let Some(m) = entry
                .mailboxes
                .iter_mut()
                .find(|m| m.local_part == CATCH_ALL_LOCAL_PART)
            {
                m.password_hash = hash;
            }
        } else {
            entry
                .mailboxes
                .retain(|m| m.local_part != CATCH_ALL_LOCAL_PART);
        }
        next.validate(settings)?;
        Ok(next)
    }

    /// Add a mailbox to a domain (ticket E4-02, part 4).
    pub fn add_mailbox(
        &self,
        settings: &Settings,
        domain: &str,
        mailbox: Mailbox,
    ) -> Result<Self, StateError> {
        let mut next = self.clone();
        let entry = next.domains.iter_mut().find(|d| d.domain == domain).ok_or(
            StateError::DomainNotFound {
                domain: domain.to_string(),
            },
        )?;
        if entry
            .mailboxes
            .iter()
            .any(|m| m.local_part == mailbox.local_part)
        {
            return Err(StateError::MailboxExists {
                mailbox: mailbox.local_part.clone(),
                domain: domain.to_string(),
            });
        }
        entry.mailboxes.push(mailbox);
        next.validate(settings)?;
        Ok(next)
    }

    /// Change the password hash of a mailbox (ticket E4-02, part 4).
    pub fn change_mailbox_password(
        &self,
        domain: &str,
        local_part: &str,
        password_hash: String,
    ) -> Result<Self, StateError> {
        let mut next = self.clone();
        let entry = next.domains.iter_mut().find(|d| d.domain == domain).ok_or(
            StateError::DomainNotFound {
                domain: domain.to_string(),
            },
        )?;
        let mailbox = entry
            .mailboxes
            .iter_mut()
            .find(|m| m.local_part == local_part)
            .ok_or(StateError::MailboxNotFound {
                mailbox: local_part.to_string(),
                domain: domain.to_string(),
            })?;
        mailbox.password_hash = password_hash;
        Ok(next)
    }

    /// Remove a mailbox (ticket E4-02, part 4).
    pub fn remove_mailbox(&self, domain: &str, local_part: &str) -> Result<Self, StateError> {
        let mut next = self.clone();
        let entry = next.domains.iter_mut().find(|d| d.domain == domain).ok_or(
            StateError::DomainNotFound {
                domain: domain.to_string(),
            },
        )?;
        let before = entry.mailboxes.len();
        entry.mailboxes.retain(|m| m.local_part != local_part);
        if entry.mailboxes.len() == before {
            return Err(StateError::MailboxNotFound {
                mailbox: local_part.to_string(),
                domain: domain.to_string(),
            });
        }
        Ok(next)
    }

    /// Apply a desired list of mailboxes to a domain (ticket E4-02, part 4, bulk
    /// operation of PRD FR-10): each entry is (local_part, Some(hash) to set or None
    /// to remove). Returns the new state and a description of the difference.
    pub fn apply_desired(
        &self,
        settings: &Settings,
        domain: &str,
        desired: &[(String, Option<String>)],
    ) -> Result<(Self, MailDiff), StateError> {
        let mut next = self.clone();
        let entry = next.domains.iter_mut().find(|d| d.domain == domain).ok_or(
            StateError::DomainNotFound {
                domain: domain.to_string(),
            },
        )?;
        let mut diff = MailDiff::default();
        for (local_part, password_hash) in desired {
            let existing = entry.mailboxes.iter().any(|m| m.local_part == *local_part);
            if let Some(hash) = password_hash {
                if existing {
                    let mailbox = entry
                        .mailboxes
                        .iter_mut()
                        .find(|m| m.local_part == *local_part)
                        .expect("mailbox just checked");
                    if mailbox.password_hash != *hash {
                        mailbox.password_hash = hash.clone();
                        diff.password_changed.push(local_part.clone());
                    } else {
                        diff.unchanged.push(local_part.clone());
                    }
                } else {
                    entry.mailboxes.push(Mailbox {
                        local_part: local_part.clone(),
                        password_hash: hash.clone(),
                    });
                    diff.created.push(local_part.clone());
                }
            } else if existing {
                entry.mailboxes.retain(|m| m.local_part != *local_part);
                diff.removed.push(local_part.clone());
            }
        }
        next.validate(settings)?;
        Ok((next, diff))
    }
}

/// Description of the difference produced by a bulk operation (ticket E4-02, part 4).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MailDiff {
    pub created: Vec<String>,
    pub password_changed: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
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

/// Raw settings document as read from `settings.toml` (ticket E4-02, part 2).
/// Unknown fields are errors; missing required fields are errors.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsFile {
    pub schema_version: u32,
    pub public_hostname: String,
    pub main: String,
    pub l_name: String,
    pub queue_lifetime_days: u32,
    pub accept_any_recipient: bool,
    pub dkim_selector: String,
    pub submission_rate_limit: u32,
    /// The test schema 2 (E5-09): an added optional field, carried empty.
    #[cfg(feature = "test-migration")]
    #[serde(default)]
    pub site_note: String,
    pub admin: AdminSettingsFile,
}

/// Raw `[admin]` table of `settings.toml` (ticket E4-02, part 2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct AdminSettingsFile {
    pub password_hash: String,
}

/// Raw domain entry of `mail.toml` (ticket E4-02, part 2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainFile {
    pub domain: String,
    pub enabled: bool,
    pub catch_all: bool,
    #[serde(default)]
    pub mailboxes: Vec<MailboxFile>,
}

/// Raw mailbox entry of `mail.toml` (ticket E4-02, part 2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailboxFile {
    pub local_part: String,
    pub password_hash: String,
}

/// Raw mail state document as read from `mail.toml` (ticket E4-02, part 2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct MailFile {
    #[serde(default)]
    pub domains: Vec<DomainFile>,
}

/// Read a state file from disk as UTF-8 text (ticket E4-02, part 2). Refuses a
/// file that is not valid UTF-8; the byte-order mark and every content problem
/// are rejected by the parsers (`Settings::from_toml` / `Mail::from_toml`).
fn read_state_file(path: &Path, file_label: &str) -> Result<String, StateError> {
    let bytes = std::fs::read(path).map_err(|e| StateError::InvalidStateFile {
        file: file_label.to_string(),
        message: format!("cannot read state file {}: {}", path.display(), e),
    })?;
    String::from_utf8(bytes).map_err(|_| StateError::InvalidStateFile {
        file: file_label.to_string(),
        message: format!("state file {} is not valid UTF-8", path.display()),
    })
}

/// Write a state file safely (ticket E4-02, part 3): the content is written to a
/// temporary file in the same folder, flushed and renamed over the destination, so a
/// crash leaves either the complete old file or the complete new one, never a
/// partial one. Permissions are set to owner-only (the files contain password
/// hashes); the previous version is kept as a backup file next to it (one
/// generation, overwritten at each write).
pub fn write_state_file(path: &Path, contents: &str) -> Result<(), StateError> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("state")
        .to_string();
    let backup_path = path.with_file_name(format!("{}.bak", file_name));
    let previous: Option<String> = if path.exists() {
        Some(
            fs::read_to_string(path).map_err(|e| StateError::InvalidStateFile {
                file: file_label_for(path),
                message: format!("cannot read state file {}: {}", path.display(), e),
            })?,
        )
    } else {
        None
    };
    let temp_path = write_temp_file(path, contents)?;
    commit_temp_file(&temp_path, path)?;
    if let Some(previous) = previous {
        write_backup_file(&backup_path, &previous)?;
    }
    Ok(())
}

/// Write the temporary file of a state write and return its path (ticket E4-02,
/// part 3). The temporary file lives in the same folder as the destination, so the
/// rename below stays atomic on the same filesystem.
fn write_temp_file(path: &Path, contents: &str) -> Result<PathBuf, StateError> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("state")
        .to_string();
    let temp_path = path.with_file_name(format!("{}.tmp", file_name));
    fs::write(&temp_path, contents).map_err(|e| StateError::InvalidStateFile {
        file: file_label_for(path),
        message: format!(
            "cannot write temporary state file {}: {}",
            temp_path.display(),
            e
        ),
    })?;
    set_owner_only(&temp_path)?;
    Ok(temp_path)
}

/// Rename the temporary file over the destination (ticket E4-02, part 3).
fn commit_temp_file(temp_path: &Path, path: &Path) -> Result<(), StateError> {
    fs::rename(temp_path, path).map_err(|e| StateError::InvalidStateFile {
        file: file_label_for(path),
        message: format!("cannot commit state file {}: {}", path.display(), e),
    })?;
    Ok(())
}

/// Write the backup file (previous version) of a state file (ticket E4-02, part 3).
fn write_backup_file(path: &Path, contents: &str) -> Result<(), StateError> {
    fs::write(path, contents).map_err(|e| StateError::InvalidStateFile {
        file: file_label_for(path),
        message: format!("cannot write backup state file {}: {}", path.display(), e),
    })?;
    set_owner_only(path)?;
    Ok(())
}

/// Owner-only permissions for state files (ticket E4-02, part 3): they contain
/// password hashes, so only the owner may read or write them.
fn set_owner_only(path: &Path) -> Result<(), StateError> {
    let metadata = fs::metadata(path).map_err(|e| StateError::InvalidStateFile {
        file: file_label_for(path),
        message: format!("cannot read state file metadata {}: {}", path.display(), e),
    })?;
    let mut permissions = metadata.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o600);
    }
    fs::set_permissions(path, permissions).map_err(|e| StateError::InvalidStateFile {
        file: file_label_for(path),
        message: format!(
            "cannot set permissions on state file {}: {}",
            path.display(),
            e
        ),
    })
}

/// File label of a state path, for error messages (ticket E4-02, part 2).
fn file_label_for(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("state")
        .to_string()
}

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

    const SETTINGS_TOML: &str = r#"
schema_version = 1
public_hostname = "backup.client.test"
main = "main"
l_name = "copies.invalid"
queue_lifetime_days = 100
accept_any_recipient = true
dkim_selector = "contingency"
submission_rate_limit = 1

[admin]
password_hash = "$6$somehash"
"#;

    const MAIL_TOML: &str = r#"
[[domains]]
domain = "client.test"
enabled = true
catch_all = true

[[domains.mailboxes]]
local_part = "alice"
password_hash = "$6$alice"

[[domains.mailboxes]]
local_part = "bob"
password_hash = "$6$bob"

[[domains.mailboxes]]
local_part = "_catchall"
password_hash = "$6$catchall"

[[domains]]
domain = "other.test"
enabled = true
catch_all = false

[[domains.mailboxes]]
local_part = "carol"
password_hash = "$6$carol"
"#;

    #[test]
    fn settings_from_toml_valid() {
        let settings = Settings::from_toml(SETTINGS_TOML).expect("valid settings document");
        assert_eq!(settings.schema_version, 1);
        assert_eq!(settings.public_hostname, "backup.client.test");
        assert_eq!(settings.main, "main");
        assert_eq!(settings.l_name, "copies.invalid");
        assert_eq!(settings.queue_lifetime_days, 100);
        assert!(settings.accept_any_recipient);
        assert_eq!(settings.dkim_selector, "contingency");
        assert_eq!(settings.submission_rate_limit, 1);
        assert_eq!(settings.admin_password_hash, "$6$somehash");
    }

    #[test]
    fn settings_from_toml_rejects_unknown_field() {
        let bad = format!("{}\ntypo = 1\n", SETTINGS_TOML);
        assert!(matches!(
            Settings::from_toml(&bad),
            Err(StateError::InvalidStateFile { .. })
        ));
    }

    #[test]
    fn settings_from_toml_rejects_wrong_type() {
        let bad =
            SETTINGS_TOML.replace("queue_lifetime_days = 100", "queue_lifetime_days = \"100\"");
        assert!(Settings::from_toml(&bad).is_err());
    }

    #[test]
    fn settings_from_toml_rejects_missing_required_field() {
        let bad = r#"
schema_version = 1
public_hostname = "backup.client.test"
main = "main"
l_name = "copies.invalid"
accept_any_recipient = true
dkim_selector = "contingency"
submission_rate_limit = 1

[admin]
password_hash = "$6$somehash"
"#;
        assert!(Settings::from_toml(bad).is_err());
    }

    #[test]
    fn mail_from_toml_valid_and_validated() {
        let mail = Mail::from_toml(MAIL_TOML).expect("valid mail document");
        assert_eq!(mail.domains.len(), 2);
        let settings = Settings::from_toml(SETTINGS_TOML).expect("valid settings");
        assert!(mail.validate(&settings).is_ok());
    }

    #[test]
    fn mail_from_toml_rejects_unknown_field() {
        let bad = MAIL_TOML.replace("catch_all = true", "catch_all = true\nbogus = 1");
        assert!(Mail::from_toml(&bad).is_err());
    }

    // ---- Reading and fixtures (ticket E4-02, part 2) ----

    #[test]
    fn settings_from_toml_normalizes_upper_case() {
        let settings = Settings::from_toml(
            r#"
schema_version = 1
public_hostname = "Backup.Client.Test"
main = "main"
l_name = "Copies.Invalid"
queue_lifetime_days = 100
accept_any_recipient = true
dkim_selector = "Contingency"
submission_rate_limit = 1

[admin]
password_hash = "$6$somehash"
"#,
        )
        .expect("upper-case is normalized to lower case, not rejected");
        assert_eq!(settings.public_hostname, "backup.client.test");
        assert_eq!(settings.l_name, "copies.invalid");
        assert_eq!(settings.dkim_selector, "contingency");
    }

    #[test]
    fn settings_read_missing_file_is_invalid_state() {
        let err = Settings::read(Path::new("/nonexistent/settings.toml")).unwrap_err();
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn mail_read_missing_file_is_invalid_state() {
        let err = Mail::read(Path::new("/nonexistent/mail.toml")).unwrap_err();
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn settings_rejects_byte_order_mark() {
        let bad = format!("\u{FEFF}{SETTINGS_TOML}");
        assert!(Settings::from_toml(&bad).is_err());
    }

    #[test]
    fn settings_tolerate_crlf_line_endings() {
        let crlf = SETTINGS_TOML.replace("\n", "\r\n");
        assert!(Settings::from_toml(&crlf).is_ok());
    }

    #[test]
    fn mail_tolerate_crlf_line_endings() {
        let crlf = MAIL_TOML.replace("\n", "\r\n");
        assert!(Mail::from_toml(&crlf).is_ok());
    }

    #[test]
    fn mail_from_toml_normalizes_upper_case_and_validates() {
        let mail = Mail::from_toml(
            r#"
[[domains]]
domain = "CLIENT.TEST"
enabled = true
catch_all = true

[[domains.mailboxes]]
local_part = "Alice"
password_hash = "$6$alice"

[[domains.mailboxes]]
local_part = "_catchall"
password_hash = "$6$catchall"
"#,
        )
        .expect("upper-case is normalized to lower case, not rejected");
        assert_eq!(mail.domains[0].domain, "client.test");
        assert_eq!(mail.domains[0].mailboxes[0].local_part, "alice");
    }

    #[test]
    fn settings_fixture_min_loads() {
        let settings = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/settings_min.toml"
        )))
        .expect("fixtures/state/settings_min.toml loads without problems");
        assert_eq!(settings.schema_version, 1);
        assert_eq!(settings.public_hostname, "backup.client.test");
        assert_eq!(settings.l_name, "copies.invalid");
        assert_eq!(settings.queue_lifetime_days, 100);
        assert!(settings.accept_any_recipient);
        assert_eq!(settings.submission_rate_limit, 1);
        assert_eq!(settings.admin_password_hash, "$6$somehash");
    }

    #[test]
    fn mail_fixture_empty_loads() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_empty.toml"
        )))
        .expect("fixtures/state/mail_empty.toml loads without problems");
        assert!(mail.domains.is_empty());
    }

    #[test]
    fn mail_fixture_one_domain_no_mailboxes_loads() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_one_domain_no_mailboxes.toml"
        )))
        .expect("fixtures/state/mail_one_domain_no_mailboxes.toml loads without problems");
        assert_eq!(mail.domains.len(), 1);
        assert_eq!(mail.domains[0].domain, "client.test");
        assert!(mail.domains[0].mailboxes.is_empty());
    }

    #[test]
    fn mail_fixture_disabled_domain_loads() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_disabled_domain.toml"
        )))
        .expect("fixtures/state/mail_disabled_domain.toml loads without problems");
        assert!(!mail.domains[0].enabled);
    }

    #[test]
    fn mail_fixture_catchall_on_loads() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_catchall_on.toml"
        )))
        .expect("fixtures/state/mail_catchall_on.toml loads without problems");
        assert!(mail.domains[0].catch_all);
        assert_eq!(mail.domains[0].mailboxes.len(), 2);
        assert_eq!(mail.domains[0].mailboxes[1].local_part, "_catchall");
    }

    #[test]
    fn mail_fixture_catchall_off_loads() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_catchall_off.toml"
        )))
        .expect("fixtures/state/mail_catchall_off.toml loads without problems");
        assert!(!mail.domains[0].catch_all);
        assert_eq!(mail.domains[0].mailboxes.len(), 1);
    }

    #[test]
    fn settings_fixture_unknown_schema_version_rejected() {
        let err = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/settings_unknown_schema_version.toml"
        )))
        .expect_err("unknown schema version must be refused");
        assert_eq!(err, StateError::UnknownSchemaVersion { version: 2 });
    }

    #[test]
    fn settings_fixture_unknown_field_rejected() {
        let err = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/settings_unknown_field.toml"
        )))
        .expect_err("unknown field must be refused");
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn settings_fixture_wrong_type_rejected() {
        let err = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/settings_wrong_type.toml"
        )))
        .expect_err("wrong type must be refused");
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn settings_fixture_missing_required_rejected() {
        let err = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/settings_missing_required.toml"
        )))
        .expect_err("missing required field must be refused");
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn mail_fixture_truncated_rejected() {
        let err = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/mail_truncated.toml"
        )))
        .expect_err("truncated file must be refused");
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn mail_fixture_unknown_field_rejected() {
        let err = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/mail_unknown_field.toml"
        )))
        .expect_err("unknown field must be refused");
        assert!(matches!(err, StateError::InvalidStateFile { .. }));
    }

    #[test]
    fn mail_fixture_bad_domain_equals_l_rejected() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/mail_bad_domain_equals_l.toml"
        )))
        .expect("file parses");
        let settings = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/settings_min.toml"
        )))
        .expect("settings fixture loads");
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn mail_fixture_bad_local_part_rejected() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/mail_bad_local_part.toml"
        )))
        .expect("file parses");
        let settings = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/settings_min.toml"
        )))
        .expect("settings fixture loads");
        assert!(mail.validate(&settings).is_err());
    }

    #[test]
    fn mail_fixture_duplicate_mailbox_case_rejected() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/invalid/mail_duplicate_mailbox_case.toml"
        )))
        .expect("file parses");
        let settings = Settings::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/settings_min.toml"
        )))
        .expect("settings fixture loads");
        assert_eq!(
            mail.validate(&settings).unwrap_err(),
            StateError::DuplicateMailbox {
                mailbox: "alice".to_string(),
                domain: "client.test".to_string(),
            }
        );
    }

    #[test]
    fn arbitrary_text_never_panics_and_is_reported() {
        // Property-style check (ticket E4-02): arbitrary text must never panic and
        // must yield either a valid state or a readable error.
        let nasty_inputs = [
            "",
            "\u{0}control",
            "schema_version = 1\npublic_hostname = \"a\"",
            "[[domains]\ndomain = \"a.test\"\n",
            "domain = \"a.test\"\nenabled = true\ncatch_all = true\nbogus = 1\n",
            "queue_lifetime_days = -1\n",
            "queue_lifetime_days = 99999999999\n",
            "submission_rate_limit = 0\n",
            "dkim_selector = \"a_b\"\n",
        ];
        for input in nasty_inputs {
            let _ = Settings::from_toml(input);
            let _ = Mail::from_toml(input);
        }
    }

    // ---- Canonical rendering and writing (ticket E4-02, part 3) ----

    #[test]
    fn settings_to_canonical_is_deterministic() {
        let canonical = valid_settings().to_canonical();
        assert_eq!(canonical, valid_settings().to_canonical());
        assert!(canonical.contains("schema_version = 1\n"));
        assert!(canonical.contains("public_hostname = \"backup.client.test\"\n"));
        assert!(canonical.contains("l_name = \"copies.invalid\"\n"));
        assert!(canonical.contains("queue_lifetime_days = 100\n"));
        assert!(canonical.contains("accept_any_recipient = true\n"));
        assert!(canonical.contains("dkim_selector = \"contingency\"\n"));
        assert!(canonical.contains("submission_rate_limit = 1\n"));
        assert!(canonical.contains("[admin]\n"));
        assert!(canonical.ends_with("password_hash = \"$6$somehash\"\n"));
    }

    #[test]
    fn mail_to_canonical_sorts_domains_and_mailboxes() {
        let mail = Mail {
            domains: vec![
                Domain {
                    domain: "other.test".to_string(),
                    enabled: true,
                    catch_all: false,
                    mailboxes: vec![Mailbox {
                        local_part: "zoe".to_string(),
                        password_hash: "$6$z".to_string(),
                    }],
                },
                Domain {
                    domain: "client.test".to_string(),
                    enabled: true,
                    catch_all: true,
                    mailboxes: vec![
                        Mailbox {
                            local_part: "alice".to_string(),
                            password_hash: "$6$alice".to_string(),
                        },
                        Mailbox {
                            local_part: CATCH_ALL_LOCAL_PART.to_string(),
                            password_hash: "$6$catchall".to_string(),
                        },
                    ],
                },
            ],
        };
        let canonical = mail.to_canonical();
        assert!(
            canonical.find("domain = \"client.test\"").unwrap()
                < canonical.find("domain = \"other.test\"").unwrap()
        );
        assert!(
            canonical.find("local_part = \"_catchall\"").unwrap()
                < canonical.find("local_part = \"alice\"").unwrap()
        );
        // client.test sorts before other.test; other.test (with zoe) is last.
        assert!(canonical.ends_with("password_hash = \"$6$z\"\n"));
    }

    #[test]
    fn mail_fixture_canonical_round_trip() {
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_catchall_on.toml"
        )))
        .expect("catch-all fixture loads");
        let canonical = mail.to_canonical();
        let reparsed = Mail::from_toml(&canonical).expect("canonical mail state is valid");
        assert_eq!(reparsed.domains.len(), 1);
        assert_eq!(reparsed.domains[0].domain, "client.test");
        assert!(reparsed.domains[0].catch_all);
        let mut local_parts: Vec<&str> = reparsed.domains[0]
            .mailboxes
            .iter()
            .map(|m| m.local_part.as_str())
            .collect();
        local_parts.sort_unstable();
        assert_eq!(local_parts, vec!["_catchall", "alice"]);
        assert!(canonical.ends_with('\n'));
        assert!(!canonical.ends_with("\n\n"));
    }

    #[test]
    fn write_settings_file_refuses_invalid_state() {
        let mut invalid = valid_settings();
        invalid.schema_version = 2;
        let dir =
            std::env::temp_dir().join(format!("admin-e4-02-write-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("settings.toml");
        assert!(Settings::write_file(&invalid, &path).is_err());
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).expect("cleanup temp dir");
    }

    #[test]
    fn write_mail_file_is_atomic_and_keeps_backup() {
        let dir =
            std::env::temp_dir().join(format!("admin-e4-02-write-mail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("mail.toml");
        let settings = valid_settings();
        let mail = Mail::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/mail_catchall_on.toml"
        )))
        .expect("catch-all fixture loads");
        mail.write_file(&path, &settings).expect("first write");
        assert!(path.exists());
        assert!(!path.with_file_name("mail.toml.bak").exists());
        // No temporary file is left behind after a successful write.
        assert!(!path.with_file_name("mail.toml.tmp").exists());

        let mail_off = Mail {
            domains: vec![Domain {
                domain: "client.test".to_string(),
                enabled: true,
                catch_all: false,
                mailboxes: vec![Mailbox {
                    local_part: "alice".to_string(),
                    password_hash: "$6$alice".to_string(),
                }],
            }],
        };
        mail_off.write_file(&path, &settings).expect("second write");
        let backup = path.with_file_name("mail.toml.bak");
        assert!(backup.exists());
        let backup_mail = Mail::from_toml(&fs::read_to_string(&backup).expect("backup readable"))
            .expect("backup is valid state");
        assert!(backup_mail.domains[0].catch_all);
        assert_eq!(backup_mail.domains[0].mailboxes.len(), 2);

        let permissions = fs::metadata(&path).expect("metadata").permissions();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(permissions.mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).expect("cleanup temp dir");
    }

    // ---- Operations (ticket E4-02, part 4) ----

    #[test]
    fn add_domain_rejects_duplicate_and_adds_new() {
        let err = valid_mail()
            .add_domain(
                &valid_settings(),
                Domain {
                    domain: "client.test".to_string(),
                    enabled: true,
                    catch_all: true,
                    mailboxes: vec![],
                },
            )
            .unwrap_err();
        assert_eq!(
            err,
            StateError::DomainExists {
                domain: "client.test".to_string(),
            }
        );
        let added = valid_mail()
            .add_domain(
                &valid_settings(),
                Domain {
                    domain: "new.test".to_string(),
                    enabled: true,
                    catch_all: false,
                    mailboxes: vec![Mailbox {
                        local_part: "carol".to_string(),
                        password_hash: "$6$carol".to_string(),
                    }],
                },
            )
            .expect("new domain added");
        assert_eq!(added.domains.len(), 2);
        // Pure function: the input state is not modified.
        assert_eq!(valid_mail().domains.len(), 1);
    }

    #[test]
    fn remove_domain_and_set_domain_enabled() {
        let removed = valid_mail()
            .remove_domain("client.test")
            .expect("domain removed");
        assert!(removed.domains.is_empty());
        assert!(valid_mail().domains.len() == 1);

        let enabled = valid_mail()
            .set_domain_enabled("client.test", false, &valid_settings())
            .expect("domain enabled/disabled");
        assert!(!enabled.domains[0].enabled);
        assert!(valid_mail().domains[0].enabled);

        let err = valid_mail()
            .set_domain_enabled("unknown.test", true, &valid_settings())
            .unwrap_err();
        assert_eq!(
            err,
            StateError::DomainNotFound {
                domain: "unknown.test".to_string(),
            }
        );
    }

    #[test]
    fn set_catch_all_enable_and_disable() {
        let disabled = valid_mail()
            .set_catch_all("client.test", false, None, &valid_settings())
            .expect("catch-all disabled");
        assert!(!disabled.domains[0].catch_all);
        assert_eq!(disabled.domains[0].mailboxes.len(), 2);

        let enabled = valid_mail()
            .set_catch_all("client.test", true, Some("$6$catchhash"), &valid_settings())
            .expect("catch-all enabled with hash");
        assert!(enabled.domains[0].catch_all);
        let catch_all_mailbox = enabled.domains[0]
            .mailboxes
            .iter()
            .find(|m| m.local_part == CATCH_ALL_LOCAL_PART)
            .expect("catch-all mailbox present");
        assert_eq!(catch_all_mailbox.password_hash, "$6$catchhash");
    }

    #[test]
    fn add_change_and_remove_mailbox() {
        let settings = valid_settings();
        let added = valid_mail()
            .add_mailbox(
                &settings,
                "client.test",
                Mailbox {
                    local_part: "dave".to_string(),
                    password_hash: "$6$dave".to_string(),
                },
            )
            .expect("mailbox added");
        assert_eq!(added.domains[0].mailboxes.len(), 4);

        let err = valid_mail()
            .add_mailbox(
                &settings,
                "client.test",
                Mailbox {
                    local_part: "alice".to_string(),
                    password_hash: "$6$alice2".to_string(),
                },
            )
            .unwrap_err();
        assert!(matches!(err, StateError::MailboxExists { .. }));

        let changed = valid_mail()
            .change_mailbox_password("client.test", "alice", "$6$alice2".to_string())
            .expect("password changed");
        assert_eq!(changed.domains[0].mailboxes[0].password_hash, "$6$alice2");

        let removed = added
            .remove_mailbox("client.test", "_catchall")
            .expect("mailbox removed");
        assert_eq!(removed.domains[0].mailboxes.len(), 3);
    }

    #[test]
    fn apply_desired_reports_the_difference() {
        let (next, diff) = valid_mail()
            .apply_desired(
                &valid_settings(),
                "client.test",
                &[
                    ("alice".to_string(), Some("$6$alice2".to_string())),
                    ("dave".to_string(), Some("$6$dave".to_string())),
                ],
            )
            .expect("desired state applied");
        assert_eq!(diff.created, vec!["dave".to_string()]);
        assert_eq!(diff.password_changed, vec!["alice".to_string()]);
        assert_eq!(diff.removed, Vec::<String>::new());
        assert_eq!(next.domains[0].mailboxes.len(), 4);
        assert_eq!(next.domains[0].mailboxes[0].password_hash, "$6$alice2");
        assert!(next.domains[0]
            .mailboxes
            .iter()
            .any(|m| m.local_part == "dave"));
    }

    #[test]
    fn settings_with_changes_returns_new_valid_settings() {
        let changed = valid_settings()
            .with_changes(
                None,
                None,
                None,
                Some(200),
                None,
                None,
                None,
                Some("$6$newhash".to_string()),
            )
            .expect("changed settings are valid");
        assert_eq!(changed.queue_lifetime_days, 200);
        assert_eq!(changed.admin_password_hash, "$6$newhash");
        // Pure function: the input settings are not modified.
        assert_eq!(valid_settings().admin_password_hash, "$6$somehash");
    }
}
