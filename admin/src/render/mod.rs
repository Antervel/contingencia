// Renderers (Epic 4, ticket E4-04): pure functions from the validated state to the
// text of the generated files.
//
// The reference files in `reference/generated/` are the contract (technical.md section
// 4.4, E4-04): the renderers are pure functions of the state and produce byte-exact
// output. This module implements the first group of renderers (Postfix tables and the
// Dovecot passwd-file); the DKIM and DNS renderers follow in part 2 of the ticket.

// The part-1 API surface (all renderers) is consumed by the upcoming parts (DKIM
// renderers, reference snapshot tests, the render-to helper).
#![allow(dead_code)]

use crate::state::{Mail, Settings};

/// Dovecot service user that owns the Maildir homes (technical.md section 3.2, E1-05).
pub const DOVECOT_UID: u32 = 5000;
/// Shared group of the `mta` and `imap` containers (technical.md section 3.2, E1-05).
pub const DOVECOT_GID: u32 = 5001;
/// Base of the Maildir homes in the `imap` container (technical.md section 3.2).
pub const DOVECOT_HOME_BASE: &str = "/var/mail/vhosts";

/// A rendered file of a rendered set (ticket E4-04, step 1): the relative path inside
/// the generated folder, its content (LF line endings, final newline; an empty string
/// means a zero-byte file, as specified for the empty state), the container that reads
/// it, the permissions and whether the content holds secret material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedFile {
    pub path: String,
    pub content: String,
    pub container: String,
    pub mode: u32,
    pub secret: bool,
}

/// A set of rendered files (ticket E4-04, step 1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderedSet {
    pub files: Vec<RenderedFile>,
}

impl RenderedSet {
    /// Create a new, empty rendered set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a rendered file to the set and return it (ticket E4-04, step 1).
    pub fn add(
        &mut self,
        path: &str,
        content: &str,
        container: &str,
        secret: bool,
    ) -> &mut RenderedFile {
        self.files.push(RenderedFile {
            path: path.to_string(),
            content: content.to_string(),
            container: container.to_string(),
            mode: if secret { 0o600 } else { 0o640 },
            secret,
        });
        self.files.last_mut().expect("just pushed")
    }
}

/// Render a generated file from a header comment block and its data lines (ticket
/// E4-04): the header lines end with a final newline, then a blank line, then the data
/// lines (each with a final newline). An empty data list renders a zero-byte file (the
/// empty state, ticket E4-02/E4-04).
fn render_with_header(header: &[&str], data_lines: &[String]) -> String {
    if data_lines.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in header {
        out.push_str(line);
        out.push('\n');
    }
    out.push('\n');
    for line in data_lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn sorted_enabled_domains(mail: &Mail) -> Vec<&crate::state::Domain> {
    let mut domains: Vec<&crate::state::Domain> =
        mail.domains.iter().filter(|d| d.enabled).collect();
    domains.sort_by(|a, b| a.domain.cmp(&b.domain));
    domains
}

fn sorted_mailboxes(domain: &crate::state::Domain) -> Vec<&crate::state::Mailbox> {
    let mut mailboxes: Vec<&crate::state::Mailbox> = domain.mailboxes.iter().collect();
    mailboxes.sort_by(|a, b| a.local_part.cmp(&b.local_part));
    mailboxes
}

/// Postfix relay domains (ticket E4-04, step 2): one bare domain per line, for the
/// enabled domains of the mail state, sorted by domain (byte-wise ascending).
pub fn render_relay_domains(_settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# Relay domains for the prototype (ticket E1-10).",
        "#",
        "# Client domains accepted from any client and relayed to the fake main sink",
        "# ([main]:1025). In the final system these are generated from the admin state; in",
        "# the prototype they are hand-written from the fixtures of EPIC.md section 3.",
    ];
    let data: Vec<String> = sorted_enabled_domains(mail)
        .iter()
        .map(|d| d.domain.clone())
        .collect();
    render_with_header(&header, &data)
}

/// Postfix transport map (ticket E4-04, step 2): one `<domain> relay:[<main>]:1025` per
/// enabled domain, sorted by domain.
pub fn render_transport(settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# Transport map for the prototype (ticket E1-10).",
        "#",
        "# Relay every relay domain to the fake main sink at [main]:1025 (square brackets:",
        "# no MX lookup, so mail cannot loop back to the appliance).",
    ];
    let data: Vec<String> = sorted_enabled_domains(mail)
        .iter()
        .map(|d| format!("{} relay:[{}]:1025", d.domain, settings.main))
        .collect();
    render_with_header(&header, &data)
}

/// Postfix virtual mailbox map (ticket E4-04, step 2): one `<internal> <original>` per
/// mailbox, sorted by internal address.
pub fn render_virtual_mailboxes(settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# Internal mailbox domain L (copies.invalid) delivery addresses (ticket E1-10).",
        "#",
        "# One internal delivery address per fixture mailbox, delivered over LMTP to",
        "# the imap container (virtual_transport = lmtp:inet:imap:24).",
    ];
    let mut entries: Vec<(String, String)> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        for mailbox in sorted_mailboxes(domain) {
            entries.push((
                format!("{}@{}", mailbox.local_part, settings.l_name),
                format!("{}@{}", mailbox.local_part, domain.domain),
            ));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let data: Vec<String> = entries
        .iter()
        .map(|(internal, original)| format!("{} {}", internal, original))
        .collect();
    render_with_header(&header, &data)
}

/// Postfix recipient BCC map (ticket E4-04, step 2): exact-address entries first (sorted
/// by domain, then local part), then the catch-all entries (sorted by domain).
pub fn render_recipient_bcc(settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# BCC map for the prototype (ticket E1-10).",
        "#",
        "# One BCC copy per fixture mailbox, plus the catch-all for the client domain that",
        "# has one. The catch-all is the domain-wide BCC entry; exact-address entries take",
        "# precedence over it (hypothesis H4). The catch-all for `other.test` does not exist",
        "# in the fixtures and is deliberately absent here.",
    ];
    let mut exact: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        for mailbox in sorted_mailboxes(domain) {
            let original = format!("{}@{}", mailbox.local_part, domain.domain);
            let internal = format!("{}@{}", mailbox.local_part, settings.l_name);
            exact.push(format!("{} {}", original, internal));
        }
    }
    let mut catch_all: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        if domain.catch_all {
            catch_all.push(format!("@{} _catchall@{}", domain.domain, settings.l_name));
        }
    }
    catch_all.sort();
    let mut data = exact;
    data.extend(catch_all);
    render_with_header(&header, &data)
}

/// Postfix relay recipient policy map (ticket E4-04, step 2): bare addresses, sorted by
/// address (byte-wise ascending). In accept-any mode this table is not used (the relay
/// domains are sufficient) but the renderer emits the known addresses of the state.
pub fn render_relay_recipients(_settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# Relay recipient policy for the prototype (ticket E1-10).",
        "#",
        "# Addresses allowed to relay mail while the \"listed addresses only\" policy is",
        "# active (EPIC FR-3). In accept-any mode this table is not used and the relay",
        "# domains are sufficient.",
    ];
    let mut addresses: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        if domain.catch_all {
            addresses.push(format!("_catchall@{}", domain.domain));
        }
        for mailbox in sorted_mailboxes(domain) {
            addresses.push(format!("{}@{}", mailbox.local_part, domain.domain));
        }
    }
    addresses.sort();
    addresses.dedup();
    let data: Vec<String> = addresses;
    render_with_header(&header, &data)
}

/// Postfix sender login map (ticket E4-04, step 2): `<sender> <login>` per mailbox, sorted
/// by sender (byte-wise ascending).
pub fn render_sender_login(_settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# Sender login policy (ticket E1-10).",
        "#",
        "# Maps an envelope sender address to the SMTP AUTH login name that is allowed",
        "# to use it. Postfix enforces this on the submission service via",
        "# check_sender_login_mismatch (master.cf). Port 25 does not apply this check.",
    ];
    let mut lines: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        for mailbox in sorted_mailboxes(domain) {
            let address = format!("{}@{}", mailbox.local_part, domain.domain);
            lines.push(format!("{} {}", address, address));
        }
    }
    lines.sort();
    render_with_header(&header, &lines)
}

/// Dovecot passwd-file (ticket E4-04, step 2): one login line and one delivery line per
/// mailbox (login with the SHA-512 crypt password, delivery with an empty password),
/// sorted by address (byte-wise ascending).
pub fn render_dovecot_users(settings: &Settings, mail: &Mail) -> String {
    // One entry per line: (address, password hash or empty, home).
    let mut entries: Vec<(String, String, String)> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        for mailbox in sorted_mailboxes(domain) {
            let home = format!(
                "{DOVECOT_HOME_BASE}/{}/{}",
                domain.domain, mailbox.local_part
            );
            // Login name: `<mailbox>@<domain>`, with the password hash.
            entries.push((
                format!("{}@{}", mailbox.local_part, domain.domain),
                mailbox.password_hash.clone(),
                home.clone(),
            ));
            // Delivery name: `<mailbox>@<L>`, without password, same home.
            entries.push((
                format!("{}@{}", mailbox.local_part, settings.l_name),
                String::new(),
                home,
            ));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let data: Vec<String> = entries
        .iter()
        .map(|(address, password_hash, home)| {
            if password_hash.is_empty() {
                passwd_line(address, "", DOVECOT_UID, DOVECOT_GID, home)
            } else {
                passwd_line(address, password_hash, DOVECOT_UID, DOVECOT_GID, home)
            }
        })
        .collect();
    // The passwd-file header, then the entries. The home directory of a delivery line
    // is the home of its login mailbox (technical.md section 3.2).
    let header = [
        "# Dovecot passwd-file for the prototype (mounted read-only at /config, ticket E1-10).",
        "#",
        "# Format: user:password:uid:gid:(gecos):home:(shell):extra_fields",
        "#   - login name:       alice@client.test        -> password set, this is the mailbox user",
        "#   - delivery name:    alice@copies.invalid    -> no password, login disabled, same home",
        "#",
        "# Internal mailbox domain \"L\" is copies.invalid; the delivery names live in that",
        "# internal domain and share the Maildir of the matching login mailbox.",
    ];
    if data.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in header {
        out.push_str(line);
        out.push('\n');
    }
    out.push('\n');
    for line in data {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// One line of the Dovecot passwd-file (ticket E4-04, step 2): the eight colon-separated
/// fields `user:password:uid:gid:(gecos):home:(shell):extra_fields`.
fn passwd_line(user: &str, password: &str, uid: u32, gid: u32, home: &str) -> String {
    // The eight fields user:password:uid:gid:(gecos):home:(shell):extra_fields are
    // written as `user:pass:uid:gid::home::` (gecos, shell and extra are empty).
    format!("{}:{}:{}:{}::{}::", user, password, uid, gid, home)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            schema_version: crate::state::SCHEMA_VERSION,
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

    fn mail() -> Mail {
        Mail {
            domains: vec![crate::state::Domain {
                domain: "client.test".to_string(),
                enabled: true,
                catch_all: true,
                mailboxes: vec![
                    crate::state::Mailbox {
                        local_part: "alice".to_string(),
                        password_hash: "$6$alice".to_string(),
                    },
                    crate::state::Mailbox {
                        local_part: "_catchall".to_string(),
                        password_hash: "$6$catchall".to_string(),
                    },
                ],
            }],
        }
    }

    #[test]
    fn relay_domains_renders_enabled_domains_sorted() {
        let rendered = render_relay_domains(&settings(), &mail());
        assert_eq!(
            rendered,
            "# Relay domains for the prototype (ticket E1-10).\n\
             #\n\
             # Client domains accepted from any client and relayed to the fake main sink\n\
             # ([main]:1025). In the final system these are generated from the admin state; in\n\
             # the prototype they are hand-written from the fixtures of EPIC.md section 3.\n\
             \n\
             client.test\n"
        );
    }

    #[test]
    fn relay_domains_of_empty_state_is_zero_bytes() {
        let empty = Mail::default();
        assert_eq!(render_relay_domains(&settings(), &empty), "");
    }

    #[test]
    fn transport_renders_main_from_settings() {
        let rendered = render_transport(&settings(), &mail());
        assert_eq!(
            rendered,
            "# Transport map for the prototype (ticket E1-10).\n\
             #\n\
             # Relay every relay domain to the fake main sink at [main]:1025 (square brackets:\n\
             # no MX lookup, so mail cannot loop back to the appliance).\n\
             \n\
             client.test relay:[main]:1025\n"
        );
    }

    #[test]
    fn recipient_bcc_renders_exact_entries_then_catch_all() {
        let rendered = render_recipient_bcc(&settings(), &mail());
        assert!(rendered.contains("alice@client.test alice@copies.invalid\n"));
        assert!(rendered.contains("@client.test _catchall@copies.invalid\n"));
    }

    #[test]
    fn sender_login_renders_sender_and_login() {
        let rendered = render_sender_login(&settings(), &mail());
        assert!(rendered.contains("_catchall@client.test _catchall@client.test\n"));
    }

    #[test]
    fn dovecot_users_renders_login_and_delivery_lines() {
        let rendered = render_dovecot_users(&settings(), &mail());
        assert!(rendered.contains(
            "alice@client.test:$6$alice:5000:5001::/var/mail/vhosts/client.test/alice::\n"
        ));
        assert!(rendered.contains(
            "_catchall@copies.invalid::5000:5001::/var/mail/vhosts/client.test/_catchall::\n"
        ));
    }

    #[test]
    fn rendered_set_keeps_files_in_order() {
        let mut set = RenderedSet::new();
        set.add("postfix/relay_domains", "client.test\n", "mta", false);
        set.add("dovecot/users", "user:hash:1:1::/home::\n", "imap", true);
        assert_eq!(set.files.len(), 2);
        assert_eq!(set.files[0].path, "postfix/relay_domains");
        assert_eq!(set.files[0].mode, 0o640);
        assert!(!set.files[0].secret);
        assert_eq!(set.files[1].mode, 0o600);
        assert!(set.files[1].secret);
        assert_eq!(set.files[1].container, "imap");
    }
}
