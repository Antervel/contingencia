# Mail TLS and port 25 (ticket E5-04)

Port 25 is the only service the internet reaches. This document records how
the `mta` offers and uses TLS, how the certificate is installed and renewed,
and each protection on port 25 with its reason. The guiding rule: **a backup
mail server must accept what `main` would accept.** When in doubt, accept;
refused mail may never be retried.

Evidence: `docs/evidence/E5-04/`. Findings: `docs/FINDINGS-E5.md`, E5-04.

Software: Postfix 3.10.13 and OpenSSL 3.5 (Debian 13, package versions
`postfix 3.10.13-0+deb13u1`, `libssl3t64 3.5.x`), in the `mta` image.

## 1. Certificate

The installer provides a certificate and its key for the appliance's
**public host name**: the name in the MX record of the client domains
(`CONTINGENCY_PUBLIC_HOSTNAME`). The client's own tooling obtains and renews
it (for example certbot); the appliance does not.

Requirements (checked by `install/preflight.sh` and by the hook):

- The certificate names the public host name (subject alternative name).
- The file holds the **full chain**: the certificate, then the intermediate
  certificates. A file without intermediates gets a warning from the hook.
- The key is PEM, **not encrypted** (no pass phrase), readable by its owner
  only (mode 0600).
- Valid now; the readiness check and the monitoring check warn 21 days
  before expiry (section 6).

### Where the files go

| Setting | What |
|---|---|
| `CONTINGENCY_TLS_CERT`, `CONTINGENCY_TLS_KEY` | Where the client's tooling keeps the certificate (full chain) and key. Read by the hook and the check only. |
| `CONTINGENCY_TLS_DIR` | The appliance's own TLS folder (mode 0700), mounted **read-only into `mta` only** at `/etc/contingency/tls`. |
| `CONTINGENCY_TLS_DIR/mail.pem` | The key followed by the full chain, in one file (mode 0600), written by the hook. Postfix reads it as `smtpd_tls_chain_files`. |
| `CONTINGENCY_TLS_DIR/main-ca.pem` | Optional: the authority of `main`'s certificate, if `main` uses a private one (section 4). |

Why a folder, and why one file:

- A Docker mount of a **single file** keeps showing the old file after the
  file is replaced by a rename (the mount points at the old inode). Renewal
  tools replace files by rename (certbot changes symbolic links). The
  folder mount shows the new file.
- Key and chain in **one** file are replaced by **one** rename: no `smtpd`
  process can start between a new key and an old certificate.

The key is never copied to another container. Postfix reads it as root
before its processes drop privileges (root in the container reads a 0600
file of another owner through `DAC_OVERRIDE`, which `mta` keeps for its
queue; docs/HARDENING.md).

## 2. Server side (mail received on port 25)

| Setting | Value | Reason |
|---|---|---|
| `smtpd_tls_security_level` | `may` (set by `mta/start` when `mail.pem` exists) | Opportunistic: offered to every client, never required. Many senders cannot do TLS; requiring it would refuse their mail. Production refuses to start without `mail.pem` (`CONTINGENCY_TLS_REQUIRED=1`). |
| `smtpd_tls_protocols`, `smtpd_tls_mandatory_protocols` | `>=TLSv1.2` | TLS 1.0 and 1.1 are deprecated (RFC 8996), and the OpenSSL 3.5 of the image refuses them at its default security level anyway (they need SHA-1 signatures). A sender limited to them fails the handshake and retries without TLS (all common MTAs do): its mail is accepted in plain text, measured in the compatibility matrix. Keeping them would need security level 0 for every client: refused. **Owner decision requested** (recommendation: as set). |
| `smtpd_tls_ciphers` | `medium` (the default of 3.10) | Reviewed: excludes NULL, export and RC4 ciphers; TLS 1.3 suites are not affected by this list. For opportunistic TLS, a wider list means fewer plain-text fallbacks; a narrower one gains nothing (a sender that cannot negotiate falls back to plain text). |
| Session resumption | tickets, `smtpd_tls_session_cache_timeout = 3600s`, no cache file | Stateless tickets: nothing on disk, nothing shared between processes to go stale. |
| `smtpd_tls_loglevel` | `1` | One log line per TLS connection with protocol and cipher: `Anonymous TLS connection established from …: TLSv1.3 with cipher …`. |

Measured with `openssl s_client`: TLS 1.3 and 1.2 negotiated; 1.1 and 1.0
refused (evidence `matrix.md`, section 1).

## 3. Client side (mail the appliance sends)

| Setting | Value | Reason |
|---|---|---|
| `smtp_tls_security_level` | `may` | Webmail mail to the world: TLS when the receiving server offers it, plain otherwise (the world's servers are not ours to verify). |
| `smtp_tls_protocols` | `>=TLSv1.2` | As the server side. A server that offers only TLS 1.0/1.1 gets the message in plain text (Postfix retries without TLS at level `may`). |
| `smtp_tls_CAfile` | `/etc/postfix/tls-ca.pem` | Built at each start by `mta/start`: the system authorities (`ca-certificates`, now in the image) plus `main-ca.pem` if present. A file, not a folder: the client runs in a chroot and reads the file before entering it. |
| `smtp_tls_loglevel` | `1` | One line per TLS delivery: `Untrusted`, `Trusted` or `Verified TLS connection established to …`. |
| relay transport (to `main`) | `CONTINGENCY_MAIN_TLS`: `may` (default), `encrypt` or `verify` | Section 4. |

The hop from the webmail to the `mta` (port 587, private network) stays
unencrypted, by decision in E3.

## 4. TLS on the relay to `main`

The relay to `main` carries every queued original. A downgrade on that hop
would be silent, so the installer chooses, with `CONTINGENCY_MAIN_TLS`:

| Value | Effect | When |
|---|---|---|
| `may` (default) | TLS when `main` offers it, plain otherwise. | `main` has no TLS, or it is not known yet. |
| `encrypt` | TLS required, the certificate not checked. | `main` has TLS with a certificate that cannot be verified. |
| `verify` | TLS required, and `main`'s certificate must be signed by a known authority (or `main-ca.pem`) and name `main`'s host name as set in the admin interface (`smtp_tls_verify_cert_match = hostname`). | **Recommended** when `main` supports TLS. |

The default is `may` because the appliance cannot know `main` in advance; the
installer guide (E5-13) asks the installer to set `verify` when `main`
supports TLS. **Owner decision requested**: confirm `verify` as the
recommendation and `may` as the default.

**`main` with a private authority.** The installer copies the authority's
certificate (PEM) to `CONTINGENCY_TLS_DIR/main-ca.pem` and recreates the `mta`
(`docker compose up -d --force-recreate mta`): the file is read at start.

**When it fails** (`main`'s certificate expired, wrong name, unknown
authority, or no TLS offered under `encrypt`/`verify`): **nothing is lost or
returned.** Each message waits in the queue with the reason, for example
`(Server certificate not verified)` or `(TLS is required, but was not offered
by host main…)`; the status page's queue count rises (E4-14). When `main` is
fixed, the queue is delivered at the next retry (or at once with `postqueue
-f`). Measured: `main-tls.md`.

## 5. Renewal without loss: `install/tls/reload-hook.sh`

```
cd /opt/contingencia && install/tls/reload-hook.sh [--env .env] [CERT KEY]
```

The client's tooling calls it after each renewal, for example certbot:
`--deploy-hook "cd /opt/contingencia && install/tls/reload-hook.sh
$RENEWED_LINEAGE/fullchain.pem $RENEWED_LINEAGE/privkey.pem"`. Without
arguments it uses `CONTINGENCY_TLS_CERT` and `CONTINGENCY_TLS_KEY`. The
installer runs it once before the first start.

1. **Validate** the new files with the checks of `install/preflight.sh`
   (readable, PEM, for the public host name, valid now, key matches, key
   owner-only). Anything wrong: exit 1, **nothing changed**.
2. **Install atomically**: key and chain are written to a new file in the TLS
   folder and renamed over `mail.pem` (the old one is kept as
   `mail.pem.previous`).
3. If the `mta` runs: check that it sees the new file, **reload** it (`postfix
   reload`: sessions in progress complete; never a restart), then fetch the
   certificate port 25 serves (a TLS handshake on `CONTINGENCY_SMTP_BIND`)
   and compare its SHA-256 fingerprint with the new one. If it does not
   match within 15 seconds, the previous file is put back, the server
   reloaded, and the hook exits 3.

Exit codes: 0 installed and served, 1 refused, 2 usage, 3 not served
(restored). It never prints the key. Needs `openssl` and `docker` on the host.

Measured under continuous traffic (one message every half second over TLS,
plus a session held open across the reload): no message refused, none lost,
the open session completed, the served certificate changed; a wrong key, an
expired certificate and a certificate for another name were each refused and
left the old certificate served. Evidence: `renewal.md`.

## 6. Expiry

When the certificate expires, **mail still arrives**: senders using
opportunistic TLS do not verify the certificate, and the handshake still
succeeds. Senders that verify (DANE, MTA-STS) refuse it and retry later or
fall back to plain text, depending on their policy. Measured: `renewal.md`,
"Expiry".

How the administrator finds out, **before** expiry:

- `install/tls/check-cert.sh [--env .env] [--days 21]` checks the installed
  certificate and the one port 25 serves: WARNING within 21 days (exit 1),
  CRITICAL when expired, not yet valid, for another name or missing (exit
  2), WARNING when port 25 serves another certificate than the installed
  one (a reload was missed). The monitoring check script (E5-07) runs it.
- `install/preflight.sh` warns 21 days before expiry (E5-08, the same threshold as the monitoring check).
- **Requested change to the status page (E4-14):** a condition "the mail
  certificate expires within 21 days / has expired". The admin service has
  no access to the certificate today (only `mta` mounts the TLS folder); the
  change needs either the certificate (not the key) mounted into `admin` or a
  `docker exec` read from `mta`. Recorded as a requested change for the
  owner (`FINDINGS-E5.md`); not implemented here.
- The runbook (E5-10) covers renewal and an expired certificate.

## 7. Protections on port 25

Each one weighed against the risk of losing legitimate mail. All values are
in `prototype/config/postfix/main.cf` (the image's configuration).

| Protection | Decision | Setting | Reason and risk |
|---|---|---|---|
| Require a greeting (HELO/EHLO) | **accept** | `smtpd_helo_required = yes` | Every real MTA greets; only probes skip it. Risk: none measured. |
| Reject an invalid greeting name | **leave default (no)** | not set | Many legitimate servers greet with a bare host name, an internal name or an IP literal. The matrix sends `bad_name!` and `[192.0.2.1]`: accepted. |
| Reject a sender domain that does not exist | **accept, permanent only for non-existent domains** | `reject_unknown_sender_domain`, `unknown_address_reject_code = 550`; a temporary DNS failure is deferred (`unknown_address_tempfail_action = defer_if_permit`, 450) | A domain with no DNS can receive no reply or bounce; `main` would refuse it too. Temporary failures are deferred, so a DNS outage delays, never refuses. The client domains are exempt (they exist: their MX is this server). A domain with a **null MX** (RFC 7505, "accepts no mail") is also refused (`5.7.27`), for the same reason. |
| Open relay protection | **accept (essential)** | `smtpd_relay_restrictions = …, defer_unauth_destination` (unchanged, E1) | Only client domains are accepted from outside; other destinations get 454 (temporary, kept from E1 so a domain being added is not refused permanently). |
| Internal domain L as a recipient | **reject** | `smtpd_recipient_restrictions = check_recipient_access regexp:…/recipient_refused` (written by `mta/start` for `CONTINGENCY_INTERNAL_DOMAIN` and its subdomains); also on submission | No outside client may deliver into the copy mailboxes. **Defect found here**: until E5-04 only scenario 07 applied this block; the shipped settings accepted it. |
| Mail for the host name (`postmaster@`, `root@`) | **reject** | `mydestination =` (was the host name), `alias_maps =` | The container has no local mailboxes: such mail was accepted and then waited 100 days in the queue (measured). Now refused like any non-client domain. **Defect found here.** Address literals (`root@[127.0.0.1]`) are refused by the same table as L: Postfix counts a literal of its own address as local whatever `mydestination` says. |
| Recipient policy | unchanged | `relay_recipient_maps` (E1-06, E4-11) | Accept-any or listed-only, chosen in the admin interface. |
| Maximum message size | unchanged | `message_size_limit = 10240000` (E3-10, `CONTINGENCY_MESSAGE_SIZE_LIMIT`) | A declared size over the limit is refused at `MAIL FROM` (552), before the data. |
| Recipients per message | default kept | `smtpd_recipient_limit = 1000` | The 1001st recipient gets `452 4.5.3`, a temporary error: a legitimate sender sends the rest in a new transaction. |
| Simultaneous connections per client | default kept | `smtpd_client_connection_count_limit = 50` | A large sender flushing its queue to a backup MX opens several connections; 50 stops only floods. |
| Connection rate per client | **set** | `smtpd_client_connection_rate_limit = 60` per second (`anvil_rate_time_unit = 1s`) | A first value of 10 per second refused the matrix itself: one client making quick sessions one after another reached 11 in a second, as a sender clearing a backlog could. 60 per second stops only floods. Excess gets 421 (temporary). |
| Message rate per client | **leave default (none)** | not set | A sender flushing a backlog may send many messages quickly; the per-second window is too short to tell that from abuse. |
| Total simultaneous sessions | default kept | `default_process_limit = 100` | Bounded by the container's limits (E5-02). |
| Address probing (`VRFY`) | **accept** | `disable_vrfy_command = yes` | No legitimate use from outside. `EXPN` is not implemented by Postfix. |
| Banner | **accept** | `smtpd_banner = $myhostname ESMTP` | No software name or version. |
| Greylisting | **no** | not used | It delays mail on purpose; a backup MX exists to take mail without delay. |
| Content or reputation checks | **no** | not used | Excluded by the PRD. |

**Client address behind Docker.** The per-client limits count by the
connecting address. On a Linux host, Docker keeps the sender's address for
published ports. On Docker Desktop (the laptop) every connection comes from
the Docker gateway, so the limits act on all senders together. To check on
the test host (E5-12): the `mta` log shows real sender addresses (`connect
from …[address]`). **Pending: test host.**

## 8. SMTP smuggling

CVE-2023-51764 (Postfix, December 2023). Postfix 3.8.4/3.7.9/3.6.13/3.5.23
added `smtpd_forbid_bare_newline`; 3.9 made `normalize` the default and
`smtpd_forbid_unauth_pipelining = yes`. The image has **3.10.13**: both are
the defaults, and `main.cf` sets them explicitly. Tested with the published
sequences (`<LF>.<LF>`, `<CR><LF>.<LF>`, `<LF>.<CR><LF>`, `<CR>.<CR>`,
`<CR><LF>.<CR>`, `<CR>.<CR><LF>`): no smuggled message is accepted
(`matrix.md`, section 5).

## 9. Bounces and backscatter

In "accept any address" mode the appliance accepts mail for unknown addresses
of a client domain; `main` may later refuse them. The relay transport has
`soft_bounce = yes` (E4 decision "never bounce"): a refusal by `main` keeps the
message in the queue instead of returning it, until the queue lifetime ends,
and then a bounce goes to the envelope sender. A forged envelope sender would
then receive that bounce (backscatter). The control is the "listed addresses
only" mode, which refuses unknown addresses during the SMTP session (no
bounce at all). The PRD risk text and the operator guide describe it
(checked in E5-04, `FINDINGS-E5.md`).
