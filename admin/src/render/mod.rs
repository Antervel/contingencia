// Renderers (Epic 4, ticket E4-04): pure functions from the validated state to the
// text of the generated files.
//
// The reference files in `reference/generated/` are the contract (technical.md section
// 4.4, E4-04): the renderers are pure functions of the state and produce byte-exact
// output. This module implements the first group of renderers (Postfix tables and the
// Dovecot passwd-file); the DKIM and DNS renderers follow in part 2 of the ticket.

// The part-1 and part-2 API surface (all renderers) is consumed by the upcoming parts
// (reference snapshot tests, the render-to helper).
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
/// it, the permissions and whether the content holds secret material. A secret file is
/// readable by the shared group only (the readers that need it join group 9999, the admin
/// service's group, technical.md section 6); the other files are readable by all.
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
            mode: if secret { 0o640 } else { 0o644 },
            secret,
        });
        self.files.last_mut().expect("just pushed")
    }
}

/// Render a generated file from a header comment block and its data lines (ticket
/// E4-04): the header lines end with a final newline, then a blank line, then the data
/// lines (each with a final newline). An empty data list renders a zero-byte file (the
/// empty state, ticket E4-02/E4-04).
fn render_with_header<H, I>(header: I, data_lines: &[String]) -> String
where
    H: AsRef<str>,
    I: IntoIterator<Item = H>,
{
    if data_lines.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in header {
        out.push_str(line.as_ref());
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
    // `<domain> OK`: a texthash table needs a value on every line, or
    // Postfix ignores the line (and the domain is not a relay domain).
    let data: Vec<String> = sorted_enabled_domains(mail)
        .iter()
        .map(|d| format!("{} OK", d.domain))
        .collect();
    render_with_header(header, &data)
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
    render_with_header(header, &data)
}

/// The internal delivery name of a mailbox (technical.md section 3.1):
/// `<mailbox>^<domain>@<L>`. The domain is part of the name, so the same local
/// part in two domains gets two names (and two catch-all domains two
/// `_catchall` names); `^` is refused in local parts and domains, so the name
/// is unique. Dovecot accepts the `^` through `auth_username_chars`.
pub fn delivery_name(local_part: &str, domain: &str, l_name: &str) -> String {
    format!("{local_part}^{domain}@{l_name}")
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
                delivery_name(&mailbox.local_part, &domain.domain, &settings.l_name),
                format!("{}@{}", mailbox.local_part, domain.domain),
            ));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let data: Vec<String> = entries
        .iter()
        .map(|(internal, original)| format!("{} {}", internal, original))
        .collect();
    render_with_header(header, &data)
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
            // The catch-all mailbox `_catchall` is not an exact-address entry:
            // the catch-all is rendered as the domain-wide entry (FORMAT.md:
            // "Catch-all entries: `@<domain> _catchall^<domain>@<L>`").
            if mailbox.local_part == "_catchall" {
                continue;
            }
            let original = format!("{}@{}", mailbox.local_part, domain.domain);
            let internal = delivery_name(&mailbox.local_part, &domain.domain, &settings.l_name);
            exact.push(format!("{} {}", original, internal));
        }
    }
    let mut catch_all: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        if domain.catch_all {
            catch_all.push(format!(
                "@{} {}",
                domain.domain,
                delivery_name("_catchall", &domain.domain, &settings.l_name)
            ));
        }
    }
    catch_all.sort();
    let mut data = exact;
    data.extend(catch_all);
    render_with_header(header, &data)
}

/// Postfix relay recipient map (ticket E4-04, step 2; PRD FR-3): the recipients the
/// appliance accepts for its relay domains, `<key> OK` sorted by key (byte-wise). In
/// accept-any mode, `@<domain> OK` for every enabled domain; in listed-only mode,
/// `<mailbox>@<domain> OK` per mailbox and `@<domain> OK` for each catch-all domain
/// (a catch-all domain accepts any address).
pub fn render_relay_recipients(settings: &Settings, mail: &Mail) -> String {
    let header = [
        "# Relay recipient policy (ticket E1-10, EPIC FR-3).",
        "#",
        "# The recipients accepted for the relay domains: `@<domain> OK` accepts any",
        "# address of the domain (the accept-any policy, or a catch-all domain);",
        "# `<address> OK` accepts a listed mailbox.",
    ];
    let mut keys: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        if settings.accept_any_recipient || domain.catch_all {
            keys.push(format!("@{}", domain.domain));
            continue;
        }
        for mailbox in sorted_mailboxes(domain) {
            if mailbox.local_part != "_catchall" {
                keys.push(format!("{}@{}", mailbox.local_part, domain.domain));
            }
        }
    }
    keys.sort();
    keys.dedup();
    let data: Vec<String> = keys.iter().map(|k| format!("{k} OK")).collect();
    render_with_header(header, &data)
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
    render_with_header(header, &lines)
}

/// Dovecot passwd-file (ticket E4-04, step 2): one login line and one delivery line
/// per mailbox (login with the SHA-512 crypt password, delivery with an empty
/// password), grouped per mailbox (domains sorted, then local parts sorted;
/// within a mailbox the login line precedes the delivery line), each entry
/// followed by a blank line except the last entry (as in the reference files).
pub fn render_dovecot_users(settings: &Settings, mail: &Mail) -> String {
    let mut lines: Vec<String> = Vec::new();
    for domain in sorted_enabled_domains(mail) {
        for mailbox in sorted_mailboxes(domain) {
            let home = format!(
                "{DOVECOT_HOME_BASE}/{}/{}",
                domain.domain, mailbox.local_part
            );
            // Login name: `<mailbox>@<domain>`, with the password hash.
            lines.push(passwd_line(
                &format!("{}@{}", mailbox.local_part, domain.domain),
                &mailbox.password_hash,
                DOVECOT_UID,
                DOVECOT_GID,
                &home,
            ));
            // Delivery name: `<mailbox>^<domain>@<L>`, without password, same home.
            lines.push(passwd_line(
                &delivery_name(&mailbox.local_part, &domain.domain, &settings.l_name),
                "",
                DOVECOT_UID,
                DOVECOT_GID,
                &home,
            ));
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    // The passwd-file header, then a blank line, then the entries, each entry
    // followed by a blank line except the last entry.
    let header = [
        "# Dovecot passwd-file for the prototype (mounted at /config, ticket E1-10).",
        "#",
        "# Format: user:password:uid:gid:(gecos):home:(shell):extra_fields",
        "#   - login name:       alice@client.test        -> password set, this is the mailbox user",
        "#   - delivery name:    alice^client.test@copies.invalid -> no password, login disabled, same home",
        "#",
        "# Internal mailbox domain \"L\" is copies.invalid; the delivery names live in that",
        "# internal domain and share the Maildir of the matching login mailbox.",
    ];
    let mut out = String::new();
    for line in header {
        out.push_str(line);
        out.push('\n');
    }
    out.push('\n');
    for (index, line) in lines.iter().enumerate() {
        out.push_str(line);
        out.push('\n');
        if index + 1 < lines.len() {
            out.push('\n');
        }
    }
    out
}

/// One line of the Dovecot passwd-file (ticket E4-04, step 2): the eight colon-separated
/// fields `user:password:uid:gid:(gecos):home:(shell):extra_fields`.
fn passwd_line(user: &str, password: &str, uid: u32, gid: u32, home: &str) -> String {
    // The eight fields user:password:uid:gid:(gecos):home:(shell):extra_fields.
    // The extra field is `$` for login lines (with a password hash) and empty
    // for delivery lines (without a password), as in the reference files.
    let extra = if password.is_empty() { "" } else { "$" };
    [
        user.to_string(),
        password.to_string(),
        uid.to_string(),
        gid.to_string(),
        String::new(),
        home.to_string(),
        String::new(),
        extra.to_string(),
    ]
    .join(":")
}

// ---- DKIM renderers (ticket E4-04, step 2) ----

/// Name of the key in the KeyTable for a signing domain (decision, recorded in
/// docs/FINDINGS-E4.md): `<first label of the domain>key` (for example `client.test`
/// gives `clientkey`, matching the reference files).
pub fn dkim_key_name(domain: &str) -> String {
    let first_label = domain.split('.').next().unwrap_or(domain);
    format!("{first_label}key")
}

/// One signing key, as read from the key store (ticket E4-04, step 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DkimKey {
    pub domain: String,
    pub selector: String,
    pub key_file: String,
    /// Public key (SPKI), base64 without the `p=` prefix.
    pub public_key: String,
}

/// The dkimpy-milter configuration (ticket E4-04, step 2). The configuration is fixed
/// by the E2-02 design (signing-only mode, the fixed table paths and the fixed
/// daemon options).
pub fn render_dkimpy_milter_conf() -> String {
    let header = [
        "# dkimpy-milter configuration - generated (Epic 2, ticket E2-11).",
        "#",
        "# Signing-only (Mode s): the milter signs mail from configured domains and",
        "# never verifies or adds Authentication-Results headers.",
    ];
    let data = [
        "Syslog yes",
        "SyslogFacility mail",
        "UMask 007",
        "Mode s",
        "Socket inet:8892",
        "PidFile /run/dkimpy-milter/dkimpy-milter.pid",
        "UserID dkimpy-milter",
        "InternalHosts 127.0.0.1",
        "KeyTable /config/generated/dkim/keytable",
        "SigningTable /config/generated/dkim/signingtable",
    ];
    render_with_header(
        header,
        &data.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    )
}

/// The DKIM key table (ticket E4-04, step 2): one line per signing key,
/// `<keyname> <signing-domain>:<selector>:<keyfile>`, sorted by signing domain.
pub fn render_dkim_keytable(keys: &[DkimKey]) -> String {
    let header = [
        "# Key table for the DKIM milter - generated (Epic 2, ticket E2-11).",
        "#",
        "# One line per signing key: <keyname> <signing-domain>:<selector>:<keyfile>",
    ];
    let mut sorted: Vec<&DkimKey> = keys.iter().collect();
    sorted.sort_by(|a, b| a.domain.cmp(&b.domain));
    let data: Vec<String> = sorted
        .iter()
        .map(|k| {
            format!(
                "{} {}:{}:{}",
                dkim_key_name(&k.domain),
                k.domain,
                k.selector,
                k.key_file
            )
        })
        .collect();
    render_with_header(header, &data)
}

/// The DKIM signing table (ticket E4-04, step 2): one line per sender domain pattern,
/// `<sender-domain-pattern> <keyname>`, sorted by sender domain.
pub fn render_dkim_signingtable(keys: &[DkimKey]) -> String {
    let header = [
        "# Signing table for the DKIM milter - generated (Epic 2, ticket E2-11).",
        "#",
        "# One line per sender domain: <sender-domain-pattern> <keyname>",
    ];
    let mut sorted: Vec<&DkimKey> = keys.iter().collect();
    sorted.sort_by(|a, b| a.domain.cmp(&b.domain));
    let data: Vec<String> = sorted
        .iter()
        .map(|k| format!("*@{} {}", k.domain, dkim_key_name(&k.domain)))
        .collect();
    render_with_header(header, &data)
}

/// The DNS TXT record text for one domain (ticket E4-04, step 2), from the public key.
pub fn render_dns_txt(key: &DkimKey) -> String {
    let header: Vec<String> = vec![
        format!(
            "# DKIM TXT record for {} - text the admin interface shows the administrator",
            key.domain
        ),
        "# (ticket E2-10, worked example from the E2-03 key).".to_string(),
        "#".to_string(),
        format!("# Record name: {}._domainkey.{}", key.selector, key.domain),
        "# Record type: TXT".to_string(),
        "#".to_string(),
        "# Value as one string (~412 octets, must be split into <=255-octet character".to_string(),
        "# strings for real DNS publication):".to_string(),
    ];
    let data = format!("v=DKIM1; k=rsa; p={}", key.public_key);
    // The DNS text has no blank line between the header comment block and the data
    // line (unlike the other generated files).
    let mut out = String::new();
    for line in header {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(&data);
    out.push('\n');
    out
}

/// Render the whole file set for a state: the Postfix tables, the Dovecot user
/// file, the signer configuration files and the DNS texts (ticket E4-04, part 3).
/// The paths are relative to the generated root: the files under
/// `generated/` and the files under `dns-output/`.
/// Postfix settings from the appliance settings (ticket E4-11): one
/// `<parameter> = <value>` per line, applied in the mta container by the
/// fixed helper `apply-settings` (at container start and before each
/// reload). A parameter of a service in master.cf is written
/// `<service>/<type>/<parameter> = <value>`. Fixed order.
pub fn render_postfix_settings(settings: &Settings) -> String {
    let header = [
        "# Postfix settings of the appliance (ticket E4-11), applied with postconf by the",
        "# apply-settings helper of the mta image at start and before each reload.",
    ];
    let lifetime = format!("{}d", settings.queue_lifetime_days);
    let data = vec![
        format!("myhostname = {}", settings.public_hostname),
        format!("maximal_queue_lifetime = {lifetime}"),
        format!("bounce_queue_lifetime = {lifetime}"),
        format!(
            "submission/inet/smtpd_client_message_rate_limit = {}",
            settings.submission_rate_limit
        ),
    ];
    render_with_header(header, &data)
}

pub fn render_set(settings: &Settings, mail: &Mail, keys: &[DkimKey]) -> RenderedSet {
    let mut set = RenderedSet::new();
    set.add(
        "generated/postfix/settings.cf",
        &render_postfix_settings(settings),
        "mta",
        false,
    );
    set.add(
        "generated/postfix/relay_domains",
        &render_relay_domains(settings, mail),
        "mta",
        false,
    );
    set.add(
        "generated/postfix/transport",
        &render_transport(settings, mail),
        "mta",
        false,
    );
    set.add(
        "generated/postfix/virtual_mailboxes",
        &render_virtual_mailboxes(settings, mail),
        "mta",
        false,
    );
    set.add(
        "generated/postfix/recipient_bcc",
        &render_recipient_bcc(settings, mail),
        "mta",
        false,
    );
    set.add(
        "generated/postfix/relay_recipients",
        &render_relay_recipients(settings, mail),
        "mta",
        false,
    );
    set.add(
        "generated/postfix/sender_login",
        &render_sender_login(settings, mail),
        "mta",
        false,
    );
    set.add(
        "generated/dovecot/users",
        &render_dovecot_users(settings, mail),
        "imap",
        true,
    );
    set.add(
        "generated/dkim/dkimpy-milter.conf",
        &render_dkimpy_milter_conf(),
        "dkim",
        false,
    );
    set.add(
        "generated/dkim/keytable",
        &render_dkim_keytable(keys),
        "dkim",
        false,
    );
    set.add(
        "generated/dkim/signingtable",
        &render_dkim_signingtable(keys),
        "dkim",
        false,
    );
    for key in keys {
        set.add(
            &format!("dns-output/{}.txt", key.domain),
            &render_dns_txt(key),
            "admin",
            false,
        );
    }
    set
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
             client.test OK\n"
        );
    }

    /// The recipient policy (PRD FR-3) is in the table: accept-any
    /// accepts any address of every domain; listed-only accepts the
    /// listed mailboxes and any address of a catch-all domain.
    #[test]
    fn relay_recipients_follows_the_recipient_policy() {
        let mut mail = mail();
        let mut other = mail.domains[0].clone();
        other.domain = "other.test".to_string();
        other.catch_all = false;
        mail.domains.push(other);
        let mut s = settings();
        s.accept_any_recipient = true;
        let any = render_relay_recipients(&s, &mail);
        assert!(
            any.ends_with("\n@client.test OK\n@other.test OK\n"),
            "{any}"
        );
        s.accept_any_recipient = false;
        let listed = render_relay_recipients(&s, &mail);
        assert!(listed.contains("\n@client.test OK\n"), "{listed}");
        assert!(listed.contains("\nalice@other.test OK\n"), "{listed}");
        assert!(!listed.contains("@other.test OK\n@"), "{listed}");
        assert!(!listed.contains("_catchall@"), "{listed}");
        assert!(!listed.contains("\n@other.test OK"), "{listed}");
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
        assert!(rendered.contains("alice@client.test alice^client.test@copies.invalid\n"));
        assert!(rendered.contains("@client.test _catchall^client.test@copies.invalid\n"));
    }

    /// The same local part in two domains, and two catch-all domains, get
    /// two different delivery names: a copy for one never lands in the other's
    /// mailbox.
    #[test]
    fn delivery_names_keep_the_domain() {
        let mut mail = mail();
        let mut other = mail.domains[0].clone();
        other.domain = "other.test".to_string();
        mail.domains.push(other);
        let bcc = render_recipient_bcc(&settings(), &mail);
        assert!(bcc.contains(
            "alice@client.test alice^client.test@copies.invalid
"
        ));
        assert!(bcc.contains(
            "alice@other.test alice^other.test@copies.invalid
"
        ));
        assert!(bcc.contains(
            "@client.test _catchall^client.test@copies.invalid
"
        ));
        assert!(bcc.contains(
            "@other.test _catchall^other.test@copies.invalid
"
        ));
        let mailboxes = render_virtual_mailboxes(&settings(), &mail);
        let names: Vec<&str> = mailboxes
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .filter_map(|l| l.split(' ').next())
            .collect();
        let unique: std::collections::BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(
            names.len(),
            unique.len(),
            "delivery names repeat: {names:?}"
        );
    }

    #[test]
    fn sender_login_renders_sender_and_login() {
        let rendered = render_sender_login(&settings(), &mail());
        assert!(rendered.contains("_catchall@client.test _catchall@client.test\n"));
    }

    #[test]
    fn dovecot_users_renders_login_and_delivery_lines() {
        let rendered = render_dovecot_users(&settings(), &mail());
        let expected = r#"# Dovecot passwd-file for the prototype (mounted at /config, ticket E1-10).
#
# Format: user:password:uid:gid:(gecos):home:(shell):extra_fields
#   - login name:       alice@client.test        -> password set, this is the mailbox user
#   - delivery name:    alice^client.test@copies.invalid -> no password, login disabled, same home
#
# Internal mailbox domain "L" is copies.invalid; the delivery names live in that
# internal domain and share the Maildir of the matching login mailbox.

_catchall@client.test:$6$catchall:5000:5001::/var/mail/vhosts/client.test/_catchall::$

_catchall^client.test@copies.invalid::5000:5001::/var/mail/vhosts/client.test/_catchall::

alice@client.test:$6$alice:5000:5001::/var/mail/vhosts/client.test/alice::$

alice^client.test@copies.invalid::5000:5001::/var/mail/vhosts/client.test/alice::
"#;
        assert_eq!(rendered, expected);
    }

    #[test]
    fn rendered_set_keeps_files_in_order() {
        let mut set = RenderedSet::new();
        set.add("postfix/relay_domains", "client.test\n", "mta", false);
        set.add("dovecot/users", "user:hash:1:1::/home::\n", "imap", true);
        assert_eq!(set.files.len(), 2);
        assert_eq!(set.files[0].path, "postfix/relay_domains");
        assert_eq!(set.files[0].mode, 0o644);
        assert!(!set.files[0].secret);
        assert_eq!(set.files[1].mode, 0o640);
        assert!(set.files[1].secret);
        assert_eq!(set.files[1].container, "imap");
    }

    // ---- E4-04 part 2: DKIM renderers and DNS texts (byte-for-byte vs the reference) ----

    const DKIM_MILTER_CONF_EXPECTED: &str = r#"# dkimpy-milter configuration - generated (Epic 2, ticket E2-11).
#
# Signing-only (Mode s): the milter signs mail from configured domains and
# never verifies or adds Authentication-Results headers.

Syslog yes
SyslogFacility mail
UMask 007
Mode s
Socket inet:8892
PidFile /run/dkimpy-milter/dkimpy-milter.pid
UserID dkimpy-milter
InternalHosts 127.0.0.1
KeyTable /config/generated/dkim/keytable
SigningTable /config/generated/dkim/signingtable
"#;
    const DKIM_KEYTABLE_EXPECTED: &str = r#"# Key table for the DKIM milter - generated (Epic 2, ticket E2-11).
#
# One line per signing key: <keyname> <signing-domain>:<selector>:<keyfile>

clientkey client.test:backup:/keys/client.test/client.test.key
otherkey other.test:backup:/keys/other.test/other.test.key
"#;
    const DKIM_SIGNINGTABLE_EXPECTED: &str = r#"# Signing table for the DKIM milter - generated (Epic 2, ticket E2-11).
#
# One line per sender domain: <sender-domain-pattern> <keyname>

*@client.test clientkey
*@other.test otherkey
"#;
    const DNS_TXT_CLIENT_EXPECTED: &str = r#"# DKIM TXT record for client.test - text the admin interface shows the administrator
# (ticket E2-10, worked example from the E2-03 key).
#
# Record name: backup._domainkey.client.test
# Record type: TXT
#
# Value as one string (~412 octets, must be split into <=255-octet character
# strings for real DNS publication):
v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqPPnj0oWFDClkiomctOPDt9gBo3tKxkoFlyLdK7CU3sxmWeAdblCaxZIbTYhLu5dYNNSYQDM4AuErAPpQ0VP/8WCMb3taSaqsMkE+TprH7udefu4DbPWnamp0565QMZnjdvSFbsKBaf2kUiGSC+tTrOXdpBDOAa2ZnvafAK9/VjYjWvCwpJHxnn4vmvKIMarffLve2nxSZtECfvBglZYaF/qXamnLCghAR6IjZ3y3F6TwofD01+fSiMOTqU3rvrmCrmY2+lZhsYRhxv2wQDbt5H+e5OEeJAGm1FJ0KWi9CL6DLVjiH/sHd5Yi2Ghx+53Tk6J4cD74R6ERh/3rbkADwIDAQAB
"#;
    const DNS_TXT_OTHER_EXPECTED: &str = r#"# DKIM TXT record for other.test - text the admin interface shows the administrator
# (ticket E2-10, worked example from the E2-03 key).
#
# Record name: backup._domainkey.other.test
# Record type: TXT
#
# Value as one string (~412 octets, must be split into <=255-octet character
# strings for real DNS publication):
v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA3soFaWSFc2yZ1brXfPTxoxN8D+sYrKUI7c5F9uCKa/+1DbuLvJWA/yFkk4SQb/FsrzszLu9ccXH9NjXiqZTEMqdz5C4oV2ji88SloMYNWRzH0SAmXEx18BrWteYd/bXcaMHXonbujmqtXfUzyjd5GDaNO+KHLnmm9eeV7qOnoxI36OCkKivg8J2irdb10hGLzG+eS3Cw1AXzqctGLGtb0eyJYR4wvCeQ8j402AL8tJNXylD6w6QD9hBm7REfDhpcdMPHQtzB2hcswUyd4HgGCs24FBg9hoJK26ylAU3kgNErxF1wqJo8KFOUQ6ZY3WB9JgV760NYVAxbt6RSmf1+qwIDAQAB
"#;
    const CLIENT_PUBLIC_KEY: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqPPnj0oWFDClkiomctOPDt9gBo3tKxkoFlyLdK7CU3sxmWeAdblCaxZIbTYhLu5dYNNSYQDM4AuErAPpQ0VP/8WCMb3taSaqsMkE+TprH7udefu4DbPWnamp0565QMZnjdvSFbsKBaf2kUiGSC+tTrOXdpBDOAa2ZnvafAK9/VjYjWvCwpJHxnn4vmvKIMarffLve2nxSZtECfvBglZYaF/qXamnLCghAR6IjZ3y3F6TwofD01+fSiMOTqU3rvrmCrmY2+lZhsYRhxv2wQDbt5H+e5OEeJAGm1FJ0KWi9CL6DLVjiH/sHd5Yi2Ghx+53Tk6J4cD74R6ERh/3rbkADwIDAQAB";
    const OTHER_PUBLIC_KEY: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA3soFaWSFc2yZ1brXfPTxoxN8D+sYrKUI7c5F9uCKa/+1DbuLvJWA/yFkk4SQb/FsrzszLu9ccXH9NjXiqZTEMqdz5C4oV2ji88SloMYNWRzH0SAmXEx18BrWteYd/bXcaMHXonbujmqtXfUzyjd5GDaNO+KHLnmm9eeV7qOnoxI36OCkKivg8J2irdb10hGLzG+eS3Cw1AXzqctGLGtb0eyJYR4wvCeQ8j402AL8tJNXylD6w6QD9hBm7REfDhpcdMPHQtzB2hcswUyd4HgGCs24FBg9hoJK26ylAU3kgNErxF1wqJo8KFOUQ6ZY3WB9JgV760NYVAxbt6RSmf1+qwIDAQAB";

    fn dkim_key(domain: &str, public_key: &str) -> DkimKey {
        DkimKey {
            domain: domain.to_string(),
            selector: "backup".to_string(),
            key_file: format!("/keys/{domain}/{domain}.key"),
            public_key: public_key.to_string(),
        }
    }

    fn dkim_keys() -> Vec<DkimKey> {
        vec![
            dkim_key("client.test", CLIENT_PUBLIC_KEY),
            dkim_key("other.test", OTHER_PUBLIC_KEY),
        ]
    }

    #[test]
    fn dkim_key_name_is_first_domain_label_plus_key() {
        assert_eq!(dkim_key_name("client.test"), "clientkey");
        assert_eq!(dkim_key_name("other.test"), "otherkey");
    }

    #[test]
    fn dkimpy_milter_conf_is_byte_identical_to_the_reference() {
        assert_eq!(render_dkimpy_milter_conf(), DKIM_MILTER_CONF_EXPECTED);
    }

    #[test]
    fn dkim_keytable_is_byte_identical_to_the_reference() {
        assert_eq!(render_dkim_keytable(&dkim_keys()), DKIM_KEYTABLE_EXPECTED);
    }

    #[test]
    fn dkim_signingtable_is_byte_identical_to_the_reference() {
        assert_eq!(
            render_dkim_signingtable(&dkim_keys()),
            DKIM_SIGNINGTABLE_EXPECTED
        );
    }

    #[test]
    fn dns_txt_is_byte_identical_to_the_references() {
        assert_eq!(render_dns_txt(&dkim_keys()[0]), DNS_TXT_CLIENT_EXPECTED);
        assert_eq!(render_dns_txt(&dkim_keys()[1]), DNS_TXT_OTHER_EXPECTED);
    }

    #[test]
    fn dkim_keytable_and_signingtable_of_empty_key_list_are_zero_bytes() {
        assert_eq!(render_dkim_keytable(&[]), "");
        assert_eq!(render_dkim_signingtable(&[]), "");
    }

    // ---- E4-04 part 3: reference tests (byte-for-byte against the reference folders) ----

    fn reference_dir() -> Option<std::path::PathBuf> {
        let dir = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../reference"));
        if dir.join("state").is_dir() {
            Some(dir)
        } else {
            None
        }
    }

    fn load_reference_state() -> Option<(Settings, Mail)> {
        let dir = reference_dir()?;
        let settings = Settings::read(&dir.join("state/settings.example.toml")).ok()?;
        let mail = Mail::read(&dir.join("state/mail.example.toml")).ok()?;
        Some((settings, mail))
    }

    fn reference_public_key(domain: &str, dir: &std::path::Path) -> Option<String> {
        let path = dir.join("dns-output").join(format!("{domain}.txt"));
        let txt = std::fs::read_to_string(&path).ok()?;
        let start = txt.find("p=")? + 2;
        let rest = &txt[start..];
        let end = rest.find('\n').unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }

    fn reference_keys(dir: &std::path::Path, mail: &Mail) -> Vec<DkimKey> {
        // The reference uses the fixed selector `backup` for its keys (the
        // settings example says `contingency`; the reference is the contract).
        let mut keys = Vec::new();
        for domain in mail.domains.iter().filter(|d| d.enabled) {
            let keyfile = dir
                .join("keys-layout")
                .join(&domain.domain)
                .join(format!("{}.key", domain.domain));
            if keyfile.exists() {
                keys.push(DkimKey {
                    domain: domain.domain.clone(),
                    selector: "backup".to_string(),
                    key_file: format!("/keys/{}/{}.key", domain.domain, domain.domain),
                    public_key: reference_public_key(&domain.domain, dir)
                        .unwrap_or_else(|| panic!("dns output for domain {}", domain.domain)),
                });
            }
        }
        keys
    }

    fn collect_files(base: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![base.to_path_buf()];
        while let Some(current) = stack.pop() {
            if let Ok(entries) = std::fs::read_dir(&current) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else {
                        out.push(path);
                    }
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn render_reference_state_matches_the_reference_folders() {
        let (settings, mail) = match load_reference_state() {
            Some(loaded) => loaded,
            None => {
                println!("skipped: the reference state is not available");
                return;
            }
        };
        let dir = reference_dir().expect("reference dir");
        let keys = reference_keys(&dir, &mail);
        let set = render_set(&settings, &mail, &keys);
        if update_requested() {
            write_rendered(&dir, &set);
        }
        // Every rendered file must exist in the reference and be byte equal.
        for file in &set.files {
            let path = dir.join(&file.path);
            let expected = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("missing reference file {}: {e}", file.path));
            assert_eq!(file.content, expected, "content mismatch for {}", file.path);
        }
        // Every reference file under generated/ and dns-output/ must be present
        // in the rendered set.
        let mut expected_paths: Vec<String> = Vec::new();
        for base in [dir.join("generated"), dir.join("dns-output")] {
            for path in collect_files(&base) {
                let relative = path.strip_prefix(&dir).expect("prefix");
                expected_paths.push(relative.to_string_lossy().to_string());
            }
        }
        for path in expected_paths {
            let found = set.files.iter().any(|f| f.path == path);
            assert!(
                found,
                "reference file {path} is missing from the rendered set"
            );
        }
    }

    /// Whether the run should rewrite the reference files and the snapshots
    /// from the renderers instead of comparing (`CONTINGENCY_UPDATE_SNAPSHOTS=1`),
    /// after a format change agreed in `reference/FORMAT.md`. The diff of the
    /// rewritten files is then reviewed and committed.
    fn update_requested() -> bool {
        std::env::var("CONTINGENCY_UPDATE_SNAPSHOTS").as_deref() == Ok("1")
    }

    /// Write every file of a rendered set under `base`.
    fn write_rendered(base: &std::path::Path, set: &RenderedSet) {
        for file in &set.files {
            let path = base.join(&file.path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
            std::fs::write(&path, &file.content).expect("write rendered file");
        }
    }

    // ---- E4-04 part 3: property invariants for the fixture states ----

    fn fixture_states() -> Vec<(String, Settings, Mail)> {
        let settings = Settings::read(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/settings_min.toml"
        )))
        .expect("settings_min.toml loads");
        let dir =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/state"));
        let mut states = Vec::new();
        for entry in std::fs::read_dir(dir).expect("fixtures dir") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml")
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("mail_"))
            {
                let name = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .expect("file stem")
                    .to_string();
                let mail = Mail::read(&path).expect("mail fixture loads");
                states.push((name, settings.clone(), mail));
            }
        }
        states
    }

    fn check_file_invariants(file: &RenderedFile) {
        if !file.content.is_empty() {
            assert!(
                file.content.ends_with('\n'),
                "{}: missing final newline",
                file.path
            );
        }
        for line in file.content.lines() {
            assert!(
                !line.ends_with(' ') && !line.ends_with('\t'),
                "{}: line has trailing whitespace: {line:?}",
                file.path
            );
            assert!(
                !line.contains("BEGIN PRIVATE KEY"),
                "{}: private key material in a line",
                file.path
            );
            if file.path == "generated/dovecot/users" && !line.is_empty() && !line.starts_with('#')
            {
                // A passwd line has 8 fields: 7 colons.
                assert_eq!(
                    line.matches(':').count(),
                    7,
                    "{}: passwd line must have 8 fields: {line:?}",
                    file.path
                );
            }
        }
    }

    // The settings used by the generated states (the fixture settings).
    fn test_settings() -> Settings {
        Settings::read(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/state/settings_min.toml"
        )))
        .expect("settings_min.toml loads")
    }

    // Build a valid state with the given domain count, catch-all flag and
    // mailbox count per domain (for the property tests).
    fn generated_state(domain_count: usize, catch_all: bool, mailboxes_per_domain: usize) -> Mail {
        let mut domains = Vec::new();
        for d in 0..domain_count {
            let domain_name = format!("d{d}.test");
            let mut mailboxes = Vec::new();
            for m in 0..mailboxes_per_domain {
                mailboxes.push(crate::state::Mailbox {
                    local_part: format!("u{m}"),
                    password_hash: "$6$hash".to_string(),
                });
            }
            if catch_all {
                mailboxes.push(crate::state::Mailbox {
                    local_part: "_catchall".to_string(),
                    password_hash: "$6$catchall".to_string(),
                });
            }
            domains.push(crate::state::Domain {
                domain: domain_name.clone(),
                enabled: true,
                catch_all,
                mailboxes,
            });
        }
        Mail { domains }
    }

    fn check_render_invariants(set: &RenderedSet, mail: &Mail, settings: &Settings) {
        // Deterministic: rendering twice gives identical bytes.
        let set_again = render_set(settings, mail, &[]);
        assert_eq!(*set, set_again, "rendering must be deterministic");

        for file in &set.files {
            check_file_invariants(file);
        }

        // The `^` appears only as the separator in internal addresses
        // (virtual_mailboxes and recipient_bcc).
        for path in [
            "generated/postfix/virtual_mailboxes",
            "generated/postfix/recipient_bcc",
        ] {
            let content = set
                .files
                .iter()
                .find(|f| f.path == path)
                .map(|f| f.content.as_str())
                .unwrap_or("")
                .to_string();
            for line in content.lines() {
                if line.contains('^') {
                    assert_eq!(
                        line.matches('^').count(),
                        1,
                        "{path}: line must have exactly one '^': {line:?}"
                    );
                }
            }
        }

        // Every delivery name is unique: two mailboxes never share one, so a
        // copy never lands in another mailbox.
        let mailboxes = set
            .files
            .iter()
            .find(|f| f.path == "generated/postfix/virtual_mailboxes")
            .map(|f| f.content.as_str())
            .unwrap_or("");
        let mut names = std::collections::BTreeSet::new();
        for line in mailboxes.lines() {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            let name = line.split(' ').next().unwrap_or("");
            assert!(names.insert(name), "delivery name repeats: {name:?}");
        }

        // The dovecot/users entry count is twice the number of mailboxes.
        let users = set
            .files
            .iter()
            .find(|f| f.path == "generated/dovecot/users")
            .expect("dovecot users file");
        let entry_count = users
            .content
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .count();
        let mailbox_count: usize = mail.domains.iter().map(|d| d.mailboxes.len()).sum();
        assert_eq!(
            entry_count,
            2 * mailbox_count,
            "dovecot entry count must be twice the mailbox count"
        );
    }

    #[test]
    fn fixture_state_snapshots_match() {
        for (name, settings, mail) in fixture_states() {
            let set = render_set(&settings, &mail, &[]);
            let base =
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
                    .join(&name);
            if update_requested() {
                write_rendered(&base, &set);
            }
            // Every rendered file must have a snapshot and match byte for byte.
            for file in &set.files {
                let path = base.join(&file.path);
                let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                    panic!("missing snapshot {} for state {name}: {e}", file.path)
                });
                assert_eq!(
                    file.content, expected,
                    "snapshot mismatch for {} in state {name}",
                    file.path
                );
            }
            // Every snapshot file must be in the rendered set.
            for path in collect_files(&base) {
                let relative = path
                    .strip_prefix(&base)
                    .expect("prefix")
                    .to_string_lossy()
                    .to_string();
                assert!(
                    set.files.iter().any(|f| f.path == relative),
                    "snapshot file {relative} in state {name} is not in the rendered set"
                );
            }
        }
    }

    #[test]
    fn property_invariants_hold_for_every_fixture_state() {
        for (_name, settings, mail) in fixture_states() {
            let set = render_set(&settings, &mail, &[]);
            check_render_invariants(&set, &mail, &settings);
        }
    }

    #[test]
    fn property_invariants_hold_for_1000_generated_states() {
        // The property tests must pass for at least 1000 generated states.
        let settings = test_settings();
        let mut states = Vec::new();
        for i in 0..1000 {
            let domain_count = 1 + (i % 3);
            let catch_all = i % 2 == 0;
            let mailboxes_per_domain = 1 + (i % 5);
            let mail = generated_state(domain_count, catch_all, mailboxes_per_domain);
            states.push((settings.clone(), mail));
        }
        for (settings, mail) in states {
            let set = render_set(&settings, &mail, &[]);
            check_render_invariants(&set, &mail, &settings);
        }
    }
}
