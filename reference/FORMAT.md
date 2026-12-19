# Format specification for the generated configuration files — Epic 1, ticket E1-10

This document specifies, precisely, the format of every file under
`reference/generated/`, so that the Rust admin service can render the same bytes
from `reference/state/` and the snapshot tests in Epic 4 have a byte-exact
contract.

## Conventions

- Line endings: LF (Unix), with a final newline at the end of each file.
- Header comments: no timestamps (ticket requirement — deterministic output).
- Generated file names and locations are listed in `reference/README.md`.
- Table files with two fields (transport, virtual_mailboxes, recipient_bcc,
  sender_login) use a **single ASCII space** as field separator; no quoting is
  used, values are plain ASCII.

## Header comments (exact text)

Every generated file starts with a header comment block, followed by a blank
line, then its data lines (if any). The header comment blocks are exactly:

### `generated/postfix/relay_domains`

```
# Relay domains for the prototype (ticket E1-10).
#
# Client domains accepted from any client and relayed to the fake main sink
# ([main]:1025). In the final system these are generated from the admin state; in
# the prototype they are hand-written from the fixtures of EPIC.md section 3.
```

### `generated/postfix/transport`

```
# Transport map for the prototype (ticket E1-10).
#
# Relay every relay domain to the fake main sink at [main]:1025 (square brackets:
# no MX lookup, so mail cannot loop back to the appliance).
```

### `generated/postfix/virtual_mailboxes`

```
# Internal mailbox domain L (copies.invalid) delivery addresses (ticket E1-10).
#
# One internal delivery address per fixture mailbox, delivered over LMTP to
# the imap container (virtual_transport = lmtp:inet:imap:24).
```

### `generated/postfix/recipient_bcc`

```
# BCC map for the prototype (ticket E1-10).
#
# One BCC copy per fixture mailbox, plus the catch-all for the client domain that
# has one. The catch-all is the domain-wide BCC entry; exact-address entries take
# precedence over it (hypothesis H4). The catch-all for `other.test` does not exist
# in the fixtures and is deliberately absent here.
```

### `generated/postfix/relay_recipients`

```
# Relay recipient policy (ticket E1-10, EPIC FR-3).
#
# The recipients accepted for the relay domains: `@<domain> OK` accepts any
# address of the domain (the accept-any policy, or a catch-all domain);
# `<address> OK` accepts a listed mailbox.
```

### `generated/postfix/sender_login`

```
# Sender login policy (ticket E1-10).
#
# Maps an envelope sender address to the SMTP AUTH login name that is allowed
# to use it. Postfix enforces this on the submission service via
# check_sender_login_mismatch (master.cf). Port 25 does not apply this check.
```

### `generated/dovecot/users`

```
# Dovecot passwd-file for the prototype (mounted at /config, ticket E1-10).
#
# Format: user:password:uid:gid:(gecos):home:(shell):extra_fields
#   - login name:       alice@client.test        -> password set, this is the mailbox user
#   - delivery name:    alice^client.test@copies.invalid -> no password, login disabled, same home
#
# Internal mailbox domain "L" is copies.invalid; the delivery names live in that
# internal domain and share the Maildir of the matching login mailbox.
```

### `generated/dkim/dkimpy-milter.conf`

```
# dkimpy-milter configuration - generated (Epic 2, ticket E2-11).
#
# Signing-only (Mode s): the milter signs mail from configured domains and
# never verifies or adds Authentication-Results headers.
```

- Header comment block: as above (exact text), followed by a blank line and the
  data lines (single ASCII space as separator, LF endings, final newline, no
  timestamps):

```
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
```

- Data lines are `Name value` pairs; the signing-only mode and the table paths are
  the fields that matter to the admin service.

### `generated/dkim/keytable`

```
# Key table for the DKIM milter - generated (Epic 2, ticket E2-11).
#
# One line per signing key: <keyname> <signing-domain>:<selector>:<keyfile>
```

- Data lines: `<keyname> <signing-domain>:<selector>:<keyfile>`, one line per
  signing domain, ordered by signing domain (byte-wise ascending).

### `generated/dkim/signingtable`

```
# Signing table for the DKIM milter - generated (Epic 2, ticket E2-11).
#
# One line per sender domain: <sender-domain-pattern> <keyname>
```

- Data lines: `<sender-domain-pattern> <keyname>`, one line per sender domain,
  ordered by sender domain (byte-wise ascending).

## Postfix generated files

### `generated/postfix/relay_domains`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: `<domain> OK`, single space separator. (Changed in Epic 4: the lines
  were bare domains, which a `texthash:` table ignores, so no domain was a relay
  domain.)
- Ordering: relay domains sorted by domain, byte-wise ascending.

### `generated/postfix/transport`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: `<domain> <transport>`, single space separator; transport value
  is `relay:[main]:1025`.
- Ordering: by domain, byte-wise ascending.

### `generated/postfix/virtual_mailboxes`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: `<internal> <original>`, single space separator.
- Internal name: from mailbox `<mailbox>@<domain>` the delivery name is built as
  `<mailbox>^<domain>@<L>` (for example `alice@client.test` →
  `alice^client.test@copies.invalid`); the catch-all `_catchall@<domain>` maps to
  `_catchall^<domain>@<L>`. The domain is part of the name, so the same local part
  in two domains (and two catch-all domains) never share a delivery name. Dovecot
  accepts the `^` because `auth_username_chars` includes it (`imap` image,
  `dovecot.conf`). (Changed in Epic 4: Epic 1 had dropped the domain, `<mailbox>@<L>`,
  because Dovecot refused `^` by default; that made such names collide.) Both the local part and
  the domain are lowercased (uppercase is rejected at validation and lowercased at
  render time).
- Ordering: by internal address, byte-wise ascending.

### `generated/postfix/recipient_bcc`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: `<original> <internal>`, single space separator.
- Exact-address entries: `<mailbox>@<domain> <mailbox>^<domain>@<L>`.
- Catch-all entries: `@<domain> _catchall^<domain>@<L>`.
- Ordering: exact-address entries first (sorted by domain, then local part),
  then catch-all entries (sorted by domain).

### `generated/postfix/relay_recipients`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: `<key> OK`, single space separator (PRD FR-3). Accept-any policy:
  `@<domain> OK` for every enabled domain. Listed-only policy: `<mailbox>@<domain> OK`
  per mailbox (not the catch-all mailbox) and `@<domain> OK` for each catch-all
  domain, which accepts any address. (Changed in Epic 4: the lines were bare
  addresses, which a `texthash:` table ignores, and the accept-any policy had no
  form in the table.)
- Ordering: sorted by key, byte-wise ascending.

### `generated/postfix/settings.cf`

- Added in Epic 4 (ticket E4-11): the appliance settings that Postfix reads from
  `main.cf` and `master.cf`, which are baked into the mta image. The fixed helper
  `apply-settings` of the mta image applies them with `postconf` at container start
  and before each reload (the `Reload` known command is `apply-settings reload`); it
  refuses any parameter not on its list.
- Header comment: two lines, as rendered.
- Line format, in this fixed order: `myhostname = <public host name>`,
  `maximal_queue_lifetime = <days>d`, `bounce_queue_lifetime = <days>d`,
  `submission/inet/smtpd_client_message_rate_limit = <limit>` (a service parameter,
  applied with `postconf -P`).
- The verification checks each line against `postconf` / `postconf -P`.

### `generated/postfix/sender_login`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: `<sender> <login>`, single space separator.
- Ordering: sorted by sender, byte-wise ascending.

### `generated/dovecot/users`

- Header comment: as specified in the "Header comments (exact text)" section.
- Line format: passwd-file fields `user:password:uid:gid:(gecos):home:(shell):extra_fields`.
- One line per name: login `<mailbox>@<domain>` with SHA-512 crypt password;
  delivery `<mailbox>@<L>` with empty password.
- Ordering: per mailbox, grouped by mailbox domain then local part (byte-wise);
  within a mailbox, login line precedes delivery line.

## DKIM signing files and keys (`generated/dkim/`, `keys-layout/`, `dns-output/`)

### Generated DKIM files (`generated/dkim/`)

- `generated/dkim/dkimpy-milter.conf`, `generated/dkim/keytable` and
  `generated/dkim/signingtable` are generated from the admin state (E2-11) and
  mirror the hand-written prototype files of E2-02 once the fixture domains are
  configured.
- Regenerated on every apply: the milter configuration and both tables (pure
  functions of state).
- Created once and never regenerated: the private keys (see the keys volume below).

### Keys volume layout (`reference/keys-layout/`)

- Final layout: `/data/config/dkim/<domain>/` holding the private key and the
  public record, one folder per signing domain (technical.md section 4.3).
- Prototype layout: `prototype/keys/<domain>/<domain>.key`, bind-mounted
  read-only into the `dkim` container at `/keys` (mounted `./prototype/keys:/keys:ro`).
- Fixed file names per domain; private keys are mode 600 and readable only by the
  signer (prototype: uid 100/gid 101 `dkimpy-milter`).

### Key idempotence (E2-11)

- The admin service creates a key only when the per-domain folder is missing and
  never overwrites an existing key without an explicit administrator action. A
  re-apply of the same state leaves the key files byte-identical (E2-11).

### DNS output text (`reference/dns-output/`)

- The text the admin interface shows for a domain (E2-10) is the TXT record built
  from the public key and the selector: record name `<selector>._domainkey.<domain>`,
  type TXT, value as one string, split into character strings of at most 255 octets
  when longer (the test DNS service serves both forms equivalently).

### Empty state (E2-09)

- With no domains configured the generated signing configuration contains no
  entries and the milter starts, listens and signs nothing (E2-09 decision).

## Empty-file case

- All generated tables may be empty (first start of the finished system; the
  admin renders the initial empty config on first run). An empty generated file
  contains no header comment and no data lines: it is a zero-byte file. Postfix
  accepts empty tables and Dovecot accepts an empty passwd-file (see ticket
  E1-10 "How to test").

## File permissions and ownership

- Prototype: files under `prototype/config/` are mounted read-only into `mta`
  and `imap`.
- Finished system: files under `/data/config/generated/`, owned by the admin
  service user, mode 600 for secrets (password hashes), group-readable otherwise.

## Disabled domains

- Decision: a disabled domain is **omitted** from the generated maps (no relay,
  transport, virtual-mailbox, BCC or sender-login entries are rendered for it).
  Deactivating a domain therefore removes the corresponding generated entries on
  the next apply; re-enabling adds them again. The prototype fixtures contain no
  disabled domain, so this decision is design-time only and was validated through
  the empty-file case rather than through a live disabled-domain test.

## Validation rules for user-supplied values

- Reject: whitespace/space in local part or domain, `^` in local part or domain
  (reserved separator), control characters, uppercase (must be lowercased).
- Reasoning: spaces would break the single-space field separation of the
  two-field tables (or inject extra fields); `^` is the reserved internal-name
  separator and would make encoded names ambiguous; control characters would
  corrupt the plain-text files and log output; uppercase would break the
  byte-wise deterministic ordering and the case handling of the mail systems.

## Validation rules for the DKIM values

- Domain names: lower-case ASCII labels (alphanumerics and hyphen), not starting
  or ending with a hyphen; reject uppercase and whitespace (E2-11).
- Selector: 1-63 characters, alphanumeric plus hyphen, not starting or ending with
  a hyphen; must differ from the selector used by `main` (E2-10).
- No two domains map to the same key folder (E2-11).

## Apply sequence (distilled from ticket E1-09)

Distilled from the E1-09 reload behavior and technical.md section 4.4.

### Numbered ordering rules (DKIM, from ticket E2-09)

1. Generate and store the key (the admin service writes into the keys volume).
2. Write the signer's configuration and restart `dkim` until healthy and verified.
3. Only then write the Postfix and Dovecot files that let the domain's mailboxes
   exist and send (the Epic 1 apply sequence).
4. Show the administrator the DNS record to publish.

For a domain removal, reverse the order (mailboxes and Postfix/Dovecot entries
first, then the signer, then the key files last).

### Apply sequence table

| Kind of change | Files changed | Reload (container) | Verification |
|---|---|---|---|
| Mailbox added / changed / removed | `generated/postfix/{recipient_bcc,virtual_mailboxes,sender_login}`, `generated/dovecot/users` | `postfix reload` (mta); `doveadm reload` (imap) | Postfix lookups for changed addresses; `doveadm user` for both names; `doveadm auth test` for changed passwords |
| Domain added / removed | `generated/postfix/{relay_domains,transport}`, `generated/postfix/{relay_recipients,sender_login}` | `postfix reload` (mta) | Postfix lookups (`postmap -q`) |
| Recipient policy switched | `generated/postfix/{relay_recipients,relay_domains}` | `postfix reload` (mta) | Postfix lookups / `postconf -n` |
| Queue lifetime changed | Postfix main settings | `postfix reload` (mta) | `postconf` |
| Submission / auth / rate-limit changes | `master.cf`, Postfix main settings | restart of `mta` for `master.cf`; `postfix reload` for main settings | `postfix check`, lookups, auth tests |
| Dovecot mailbox added / password changed / removed | `generated/dovecot/users` | `doveadm reload` (imap) | `doveadm user`; `doveadm auth test` |
| Bulk edit | all affected generated files above | per-kind reloads | per-kind verifications, once for the whole set |
| DKIM domain added / removed | `generated/dkim/{signingtable,keytable}`, keys volume (`/data/config/dkim/<domain>/`) | restart of `dkim` | dkim healthy after restart; startup log lists the domain; end-to-end probe through port 587 (E2-09) |
| DKIM key replaced (simple replacement, not rotation) | keys volume, `generated/dkim/keytable` | restart of `dkim` | dkim healthy; signing probe verifies with the new key; rollback = restore previous key file |
| DKIM selector changed | `generated/dkim/dkimpy-milter.conf`, keys volume, DNS output | restart of `dkim`; publish new DNS records | restart healthy; probe signs with the new selector; warn that published records must be updated before the next delivery |

## Outputs

The `reference/` folder, `FORMAT.md`, and the apply sequence table (ticket E1-10 outputs).
