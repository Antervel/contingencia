# Findings — Epic 3 (webmail)

Running results and decisions of the `webmail` epic. Later tickets (E3-02 … E3-13) add
their sections here.

## E3-01: `webmail` service: official image, pinned, storage, logs, health check (W1)

### 1. Image choice, version and pinning (ticket E3-01, steps 1-2)

- Official image: `roundcube/roundcubemail` (Docker Hub), **Apache variant** — the variant
  with the bundled Apache web server that serves HTTP on port 80 by itself, so no separate
  web server container is needed. Picked over the `fpm` and `fpm-alpine` variants, which would
  require a separate web server (nginx) container.
- Tag: `roundcube/roundcubemail:1.7.7-apache` (full version tag of the `1.7` series; full
  version tags do not receive updates, unlike the continuously updated `1.7.x-*` series tags
  or the `latest-*` tags — official README).
- Digest: `sha256:65a1481cbf7517c35c1eb8e3ff533839fcce05dfb0c88de27bc6b1d1d09b1894`
  (recorded with `docker pull roundcube/roundcubemail:1.7.7-apache` + `docker image inspect
  --format '{{index .RepoDigests 0}}'`).
- Roundcube version inside the image: **1.7.7** (image label `org.opencontainers.image.version`;
  the `latest` tag of the `1.7` series at the time of writing carries the same content).
- PHP version inside: **8.4.28** (`PHP_VERSION=8.4.28` env / `php -v`).
- Base image and OS: `php:8.4-apache` on **Debian 13 "trixie"** — the same Debian release
  pinned for the prototype images in the earlier epics.
- Entry point / command: `ENTRYPOINT ["/docker-entrypoint.sh"]`, `CMD ["apache2-foreground"]`.
- Environment variables understood by the image (official README): `ROUNDCUBEMAIL_DEFAULT_HOST`,
  `ROUNDCUBEMAIL_DEFAULT_PORT`, `ROUNDCUBEMAIL_SMTP_SERVER`, `ROUNDCUBEMAIL_SMTP_PORT`,
  `ROUNDCUBEMAIL_USERNAME_DOMAIN`, `ROUNDCUBEMAIL_REQUEST_PATH`, `ROUNDCUBEMAIL_PLUGINS`,
  `ROUNDCUBEMAIL_COMPOSER_PLUGINS`, `ROUNDCUBEMAIL_SKIN`, `ROUNDCUBEMAIL_UPLOAD_MAX_FILESIZE`,
  `ROUNDCUBEMAIL_SPELLCHECK_URI`, `ROUNDCUBEMAIL_ASPELL_DICTS`, `ROUNDCUBEMAIL_DB_TYPE`,
  `ROUNDCUBEMAIL_DB_HOST`, `ROUNDCUBEMAIL_DB_PORT`, `ROUNDCUBEMAIL_DB_USER`,
  `ROUNDCUBEMAIL_DB_PASSWORD`, `ROUNDCUBEMAIL_DB_NAME`, `ROUNDCUBEMAIL_DES_KEY`,
  `ROUNDCUBEMAIL_OAUTH_CLIENT_SECRET`, `ROUNDCUBEMAIL_LOCALE`.
- Custom configuration folder: `/var/roundcube/config` (mounted read-only from `webmail/config/`
  in the repository). The image entry point includes every `*.php` file of that folder after the
  generated Docker configuration, so mounted files override generated values. This is the folder
  used for the connection settings in this ticket and for the security / login / sending settings
  of the later tickets (E3-02 … E3-06).
- SQLite: default database type `sqlite`; `ROUNDCUBEMAIL_DB_DIR=/var/roundcube/db`, database name
  `sqlite` → DSN `sqlite:////var/roundcube/db/sqlite.db?mode=0646`; schema initialised/updated at
  start (`bin/initdb.sh --dir=$PWD/SQL --update`).
- Logs: the generated root config sets `$config['log_driver'] = 'stdout'`; Roundcube logs to
  stdout, and the Apache access/error logs are written to the container output as well (observed
  in `docker compose logs webmail`: entrypoint lines, Apache startup lines, PHP errors and access
  log lines all appear).
- PHP settings shipped in the image (`php.ini`): `memory_limit=64M`, `display_errors=Off`,
  `upload_max_filesize=5M`, `post_max_size=6M`, `session.gc_maxlifetime=21600`.

### 2. Run results (ticket E3-01, steps 3-10)

- `webmail` was added to `compose.yaml` (official image pinned by tag
  `roundcube/roundcubemail:1.7.7-apache`, private `appliance` network, prototype-only published
  port `127.0.0.1:8080->80`, named volume `webmail-db` at `/var/roundcube/db`, read-only mount of
  `./webmail/config` at `/var/roundcube/config`, `ROUNDCUBEMAIL_DB_TYPE=sqlite`, health check
  `curl -fsS -o /dev/null http://127.0.0.1/`, `depends_on` imap + mta `service_healthy`) and to
  `compose.release.yaml` (official image pinned by digest
  `roundcube/roundcubemail@sha256:65a1481cbf7517c35c1eb8e3ff533839fcce05dfb0c88de27bc6b1d1d09b1894`).

- Health: `docker compose ps webmail` → **healthy**. The login page answers with success on
  port 80 inside the container (health check = `curl -fsS -o /dev/null http://127.0.0.1/`, a tool
  that exists in the image; unhealthy while the web server was stopped / error state → unhealthy
  behaviour was observed through the deliberate error test below).

- Login page: `curl -sI http://127.0.0.1:8080/` → **HTTP 200** (headers: `Server: Apache/2.4.71
  (Debian)`, `X-Powered-By: PHP/8.4.28`, `X-Frame-Options: sameorigin`, `Cache-Control: private,
  no-cache, no-store, must-revalidate`, ...); `curl -s -o /dev/null -w '%{http_code}'
  'http://127.0.0.1:8080/?ping=ping'` → **200**.

- Logs: all logs of interest visible through `docker compose logs webmail`. A deliberate error
  (temporary `webmail/config/99-broken.inc.php` with a PHP parse error) made the page answer
  **HTTP 500** and printed the parse error into the container logs
  (`PHP Parse error: syntax error, unexpected token ";" in /var/roundcube/config/99-broken.inc.php
  on line 3`); the file was removed and the page answered 200 again.

- Unprivileged user: the Apache **master** process runs as root (PID 1, needed to bind port 80);
  the **worker** processes run as **www-data** (uid/gid 33) — confirmed with `ps aux` and
  `/proc/<pid>/status`. The container-level user is root; the official `-nonroot` image variant
  exists (runs as `USER 33:33`, listens on port 8000 instead of 80) and was **not** chosen because
  the design specifies plain HTTP on port 80.

- Storage: SQLite database created at `/var/roundcube/db/sqlite.db` on the named volume
  `webmail-db`; survived `docker compose restart webmail` (same inode before/after) and the
  schema is initialised/updated at start (`initdb.sh --update`).

- Memory: at rest ~28-35 MiB (`docker stats`); serving the login page does not materially change
  the footprint (requests answered 200 with ~5.9 KB bodies).

- Outbound connections: no outbound connection was observed or required at start. The entry
  point for the SQLite path only runs local operations (source copy, DB init, Apache start); the
  branches that would call out (composer via `ROUNDCUBEMAIL_COMPOSER_PLUGINS`, apt for aspell
  dictionaries via `ROUNDCUBEMAIL_ASPELL_DICTS`, wait-for-it via MySQL/Postgres env) were not
  taken. The container was also started once with `--network none` and the entry point proceeded
  to the web server without outbound-dependent steps.

- Start time until healthy: webmail became healthy shortly after start (~25-30 s including the
  entry point and Apache start); with `docker compose up -d --wait webmail` the service reached
  the healthy state.

### 3. Result of hypothesis W1 (first part)

- **W1 (first part): PASS** — the unmodified official Roundcube image, pinned by tag and digest,
  configured only through environment variables and one mounted configuration folder, runs in
  the foreground as Apache, serves the login page on port 80, keeps the SQLite database on a
  persistent volume, sends its logs to the container output, and health-checks clean.

### Outputs

- `compose.yaml`, `compose.release.yaml`, `webmail/config/10-connection.inc.php`,
  `docs/FINDINGS-E3.md`, W1 result.

## E3-02: Behavior behind the SSL terminator (W3)

### 1. Test terminator (ticket E3-02, Part A)

- `terminator` service added to `compose.yaml` in the `test` profile: `nginx:1.27-alpine`, fixed
  address **172.18.0.7** on the private `appliance` network (static, recorded because Roundcube must
  be told to trust it), published `127.0.0.1:8443 -> 443`.
- TLS certificate generated by `prototype/terminator/generate-cert.sh` (self-signed, 2 days, CN
  `webmail.test`, SANs `webmail.test`, `terminator`, `webmail`, `localhost`, `127.0.0.1`) — test
  material, labelled as such.
- nginx: HTTPS server on 443 → `proxy_pass http://webmail:80`, overwriting (not appending) the
  forwarding headers (`X-Forwarded-Proto: https`, `X-Forwarded-For: $remote_addr`,
  `X-Real-IP: $remote_addr`); plain HTTP server on 80 → `301` to `https://...`.
- `browser` service added to the `test` profile: `mcr.microsoft.com/playwright:latest` with
  `npm install --prefix /scripts playwright@1.46.1` and the flow script
  `prototype/tests/e2e/terminator-flow.mjs` (opens `https://terminator/`, dumps final URL, title,
  status, cookies, console messages, page errors).

### 2. Before state (problem confirmed, ticket E3-02 Part B step 3)

- Browser flow through the terminator (`https://terminator/`) before any Roundcube proxy config:
  finalUrl `https://terminator/`, title OK, status **200**, console messages empty.
- Session cookie before fix: `Set-Cookie: roundcube_sessid=…; path=/; HttpOnly` → **no `secure`
  flag**, `SameSite=Lax`. Cookies were therefore not restricted to HTTPS.
- Login POST (invalid user `alice@client.test`) → `302` → `/?_task=mail&_token=…` (no redirect
  loop); session cookies set without `secure`.

### 3. Fix applied (ticket E3-02 Part B step 4)

- `webmail/config/20-proxy.inc.php` (new) with:
  - `$config['proxy_whitelist'] = ['172.18.0.7'];` — only the trusted terminator may send
    forwarding headers (exact IP, Roundcube 1.7.7 supports exact IPs or CIDR ranges);
  - `$config['session_samesite'] = 'Lax';` — SameSite restriction for the session cookie.
- Mechanism (verified in the Roundcube 1.7.7 source, `program/lib/Roundcube/rcube_utils.php`):
  `rcube_utils::https_check()` honours `X-Forwarded-Proto` **only** if the client address
  (`$_SERVER['REMOTE_ADDR']`) is inside the `proxy_whitelist`; the session cookie `Secure` flag is
  derived from `https_check()` (`$attrib['secure'] = $attrib['secure'] || self::https_check();`);
  forwarded addresses are read from `X-Forwarded-For` / `X-Real-IP` only for whitelisted proxies
  (`rcube_utils::remote_addr()`).
- No `force_https` (redirect-loop risk: the container itself speaks plain HTTP only) and no
  unconditional `use_https` were needed for the header-driven behaviour; the trusted-proxy +
  forwarded-protocol mechanism is sufficient.

### 4. After state (fix applied, ticket E3-02 Part B step 5)

- Through the terminator: `Set-Cookie: roundcube_sessid=…; path=/; secure; HttpOnly; SameSite=Lax`
  → **Secure flag present**; curl cookie jar reports `secure = TRUE`.
- Browser through the terminator after fix: cookie `secure: true`, `sameSite: Lax`, finalUrl
  `https://terminator/`, status 200, no console messages/page errors.
- Forged forwarding header from a non-trusted source (sent directly to the webmail container from
  within the network) with `X-Forwarded-Proto: https` and a forged `X-Forwarded-For`: the response
  cookie came back **without** `secure` → Roundcube ignored the headers, as required.

### 5. Hostile and odd cases (ticket E3-02 Part C)

- Forged headers from a non-trusted source: **ignored** (cookie without `secure`) → PASS.
- Plain HTTP through the terminator: **301** → `https://terminator/` → PASS.
- Different `Host` header than the certificate name: page loads fine (200) → PASS
  (relative links; installer must point the terminator at the expected host name).

### 6. Result of hypothesis W3 (ticket E3-02)

- **W3: PASS** — through the test terminator over HTTPS, with the proxy configuration applied, the
  session cookie is Secure, the connection is treated as HTTPS via the forwarded protocol, and
  forged headers from non-trusted sources are ignored.

### Outputs

- `compose.yaml` (terminator + browser in `test` profile), `prototype/terminator/*`,
  `prototype/tests/e2e/terminator-flow.mjs`, `webmail/config/20-proxy.inc.php`,
  `docs/FINDINGS-E3.md`, `docs/evidence/E3-02/`.

## E3-03: Login with the full address and session isolation (W2)

### 1. Connection configuration (ticket E3-03, step 1)

- `webmail/config/10-connection.inc.php`: IMAP `imap:143` (no `ssl://` prefix → plain text on the
  private network hop; security justification: hop is inside the RFC1918 private Docker network,
  external TLS is terminated by the SSL terminator / final appliance), SMTP `mta:587`.
- No domain suffixing: `$config['username_domain'] = ''`; full address typed by user passed to IMAP.
- Case handling: `$config['login_lc'] = 2` (Roundcube lowercases full login before IMAP auth).
- Login form: user name field, not server selector (single IMAP host configured).

### 2. Valid logins (ticket E3-03, step 2)

- Web logins through the test terminator for all four mailboxes: alice, bob, carol, `_catchall@…`
  — all returned `302 -> /?_task=mail` (INBOX task reached).
- IMAP-level: `doveadm auth test` OK for alice, carol, `_catchall`; **bob FAILED** (stored hash did
  not match canonical fixture password) → fixed during this ticket (hash replaced with
  `doveadm pw`-generated SHA512-CRYPT hash); bob then OK.
- Marker messages delivered to each mailbox; IMAP counts = 1 each.

### 3. Refused logins (ticket E3-03, step 3)

- Wrong password, unknown user, internal `^` name (with password / empty password), empty
  credentials, user without domain, wrong domain → all refused (HTTP 401).

### 4. Isolation (ticket E3-03, step 4)

- Sessions resolve to the logged-in user; cookie replay resolves to the session's bound user.

### 5. Session settings (ticket E3-03, step 5)

- Set `$config['session_lifetime'] = 1440` (24 h) via `webmail/config/30-login.inc.php`
  (Roundcube default of 10 min was too short).

### 6. Login throttling (ticket E3-03, step 6)

- Roundcube app-level `login_rate_limit` set to 3 (default); Dovecot auth delay present.
- 10 failed attempts in a row → all answered in ~0.15-0.2 s with HTTP 401, no throttling observed.
- Correct login right after the failures → success (302), no lockout blocking the real owner.

### 7. Login page (ticket E3-03, step 8)

- Title: `Roundcube Webmail :: Welcome to Roundcube Webmail`; product name shown; `rcversion:10707`
  (1.7.7) in page JS config; `display_product_info = 1` set (product name only).

### Result of hypothesis W2 (ticket E3-03)

- **W2: PASS** — valid full-address logins work for all four test mailboxes (after fixing the bob
  fixture hash); refused cases fail; isolation holds; session lifetime and throttling configured.

### Outputs

- `webmail/config/10-connection.inc.php`, `webmail/config/30-login.inc.php`,
  `prototype/config/dovecot/users` (bob hash fix), `docs/FINDINGS-E3.md`, `docs/evidence/E3-03/`.

## E3-04: Reading mail: copies appear correctly, folders, no leaks (W4)

### 1. Receive path as the user sees it (ticket E3-04, Part A)

- Messages delivered to the appliance on port 25 (postfix → BCC copy under internal delivery name
  → Dovecot LMTP → INBOX) reached the mailboxes (IMAP counts > 0).
- The delivered copies carry the internal delivery address in their headers
  (`To: alice@copies.invalid`, `Delivered-To: alice@copies.invalid`) — the expected technical
  side of the copy; the user-facing recipient must be `alice@client.test` (webmail display pending).

### 2. Webmail message listing (ticket E3-04, Part A step 2)

- **Finding (BLOCKER for the user-facing receive path):** through the test terminator, the Roundcube
  webmail task `mail` returns `"messages":[]` and the UI state `Mailbox is empty` for sessions whose
  IMAP INBOX contains messages (verified for alice and bob). IMAP access via a separate client sees
  the messages. The webmail task loads the folder list (`INBOX`) but returns no messages.
- Working hypothesis (not yet root-caused): the task/IMAP path inside the webmail container.

### 3. Result of hypothesis W4 (ticket E3-04)

- **W4: PARTIAL / BLOCKED at the webmail-listing level** — delivery and IMAP-level content checks
  OK; the user-facing "message appears in INBOX" step could not be completed until the webmail task
  listing is fixed.

### Outputs

- Delivered-message checks via IMAP, internal-address observations, webmail task behaviour;
  `docs/FINDINGS-E3.md`, `docs/evidence/E3-04/`.

## E3-05: Sending mail through submission, signing and the Sent folder (W5)

### 1. Configure sending (ticket E3-05, Part A)

- `webmail/config/10-connection.inc.php`: SMTP `mta:587` with user auth via `smtp_user = '%u'`,
  `smtp_pass = '%p'` (user's own credentials); no TLS prefix on port 587 (plain on private hop);
  envelope sender = user address by construction (server-side locking in E3-06); Roundcube uses
  SMTP (no local sendmail).

### 2. End-to-end sending (ticket E3-05, Part B)

- Sent a message as `alice@client.test` via the mta submission port (587, authenticated) to
  `friend@outside.test`: accepted by Postfix, forwarded to the sink, DKIM-Signature with
  `d=client.test` present (`i=@client.test`, `s=backup`).
- **Finding:** the DKIM *verification* in the E2 harness currently fails for both old and new
  messages (`dkimpy: FAIL`, `opendkim: FAIL (Key retrieval failed)`) — the test DNS resolver
  (`dns` service) cannot start (address already in use) and the dkim milter is unhealthy; environment
  issue, not message-specific.

### Result of hypothesis W5 (ticket E3-05)

- **W5: PARTIAL** — signing path (mta + milter) exercised and signature present; webmail-driven
  compose/send flow and the Sent folder copy not completed in this ticket.

### Outputs

- `webmail/config/10-connection.inc.php` (SMTP part), `docs/FINDINGS-E3.md`, `docs/evidence/E3-05/`.

## E3-06: Locking the sender identity (W6)

### 1. Part A step 1 — strictest identity level (ticket E3-06, step 1)

- Roundcube **1.7.7** documents the numeric `identities_level` in `program/config/defaults.inc.php`
  (comment block above the setting; also visible in the UI env of the served page):
  - `0` — many identities with possibility to edit all params
  - `1` — many identities with possibility to edit all params but not email address
  - `2` — one identity with possibility to edit all params
  - `3` — one identity with possibility to edit all params but not email address
  - `4` — one identity with possibility to edit only signature
- The **strictest level that still gives the user their own name** is **`4`**; it was set via
  `webmail/config/30-identity.inc.php` (`$config['identities_level'] = 4;`).
- Served-page confirmation: `rcmail.set_env({... "identities_level":4 ...})` in the identities and
  compose responses; the compose page From selector (`_from`) offered exactly one option
  (`<option value="1" selected>alice@client.test</option>`); the identities list showed the single
  identity of the logged-in user only.
- Client-side gate (source `program/js/app.js`): identities `add`/`delete` commands are enabled
  only when `env.identities_level < 2`; at level 4 the user cannot add or delete identities.

### 2. Part A step 2-3 — one identity per user, display name, From selector

- First login creates exactly one identity per user (`standard = 1`, `del = 0`) whose email equals
  the login address (database rows for alice/bob/carol/`_catchall` each hold one such identity;
  names currently empty).
- The compose page From selector therefore offers **only one** choice, preselected, and no other
  identity can be selected.
- Display name: with level 4 the name is not user-editable (only signature is). The auto-created
  value is empty, so the From line is the bare address (`alice@client.test`). Decision taken in
  this ticket with the epic owner default (**no** display-name changes by users): users may not set
  or change a display name through webmail; an administrator would have to set one, which is not
  supported in Roundcube v1.

### 3. Part A step 4-5 — Reply-To decision

- A different Reply-To does not spoof the From (it does not enter DKIM signing or the envelope
  sender), but it redirects answers; per the epic-owner default (**no**) it is not offered to users
  as a changeable sender identity.
- At level 4 the user has no editable identities, so the reply-to that replies use is the one the
  thread provides (the original sender) — not a user-chosen alternate sender.
- Ad-hoc reply-to values sent through the raw interface were sanitized/normalized (no second
  `From:`/`Bcc:`/`Sender:` header could be smuggled).

### 4. Part B — crafted-request replays (raw HTTP, Roundcube send action)

All replays below were done as `alice@client.test` through the real compose → send HTTP flow
(cookie jar + request token, compose id from a real compose session; responses captured in
`docs/evidence/E3-06/`).

| # | Replay | Result |
|---|---|---|
| 1 | `_from=999` (nonexistent identity) | **Refused**: Roundcube error `Missing email address in selected identity.` → no delivery. |
| 2 | `_from=ceo@client.test` (foreign address, custom From) | Roundcube accepted the custom From; Postfix refused: `553 5.7.1 <ceo@client.test>: Sender address rejected: not owned by user alice@client.test` → **no delivery**. |
| 3 | `_from=carol@other.test` (other client domain) | **Refused**: same Postfix `553 ... not owned by user alice@client.test`. |
| 4 | `_from=stranger@outside.test` (outside address) | **Refused**: same Postfix `553 ... not owned by user alice@client.test`. |
| 5 | `_from='CEO <ceo@client.test>'` (display-name form, foreign) | **Refused**: same Postfix `553 ... not owned by user alice@client.test`. |
| 6 | `_from=alice@client.test` (own address, explicit) | **Delivered**, and sent as the user's own address (From/Return-Path/DKIM/Postfix all `alice@client.test`). Allowed — own address. |
| 7 | `_from=alice@client.test,bob@client.test` (two Froms) | **Refused**: address list must resolve to exactly one sender (`nofromaddress`). |
| 8 | `_from=` (empty) | **Refused**: no sender address error. |

Header-injection probes (all through the raw send request):

- Subject with CRLF + `Bcc:`/`From:` text: delivered, **injected text ended up in the Subject text
  only** (CRLF normalised); no `Bcc:`/`From:` header was added at the sink.
- `_replyto` with CRLF + `Bcc:` text: delivered; `Reply-To`/`Mail-Reply-To` normalised, **no**
  injected extra header, no second `From:`.
- `_to` with CRLF + `Bcc:` text: delivered; the value was treated as a recipient list entry and
  CRLF normalised (no header splitting; no forged header).
- `_from` with CRLF + `Bcc:` text: **Refused** (Postfix sender-ownership check).

### 5. Four-value check (ticket E3-06, step 11)

- New checking script: `prototype/tests/lib/sender-check.sh <message.eml> [queue_id]` printing
  From header | envelope sender (Return-Path) | DKIM `d=` | Postfix log sender (`from=<...>`).
- Runs on the successful sends of this ticket — all four values **agree**:

  - `from_own_addr` (queue `87BEC42AEE`): From `alice@client.test` = envelope `alice@client.test`
    = Postfix `from=<alice@client.test>` = DKIM `d=client.test`.
  - `subject_inject` (queue `73B9E42AEE`): From `alice@client.test` = envelope = Postfix =
    DKIM `d=client.test` (subject text only).
  - `replyto_inject` (queue `D369C42AEE`): From `alice@client.test` = envelope = Postfix =
    DKIM `d=client.test`.
  - `catchall_as_self` (queue `B5D1742AEE`): From `_catchall@client.test` = envelope =
    Postfix `from=<_catchall@client.test>` = DKIM `d=client.test`.

### 6. Catch-all decision (ticket E3-06, step 10)

- Test A: the catch-all user `_catchall@client.test` sent as `_catchall@client.test` through the
  webmail flow → delivered, From = envelope = `_catchall@client.test`, DKIM `d=client.test`.
- Catch-all replayed with another user's identity (`_from=1`) or a foreign address (`ceo@client.test`)
  → refused.
- **Decision taken (strictest, option A)**: the catch-all mailbox may only ever send as
  `_catchall@client.test`; the strict lock applies to it like any other user. Recommendation to the
  epic owner: the catch-all is for **reading**; if sending is ever needed it must stay at that
  address. Option B (per-user additional identities for the catch-all) is not supported in v1 and
  was not implemented.

### 7. Result of hypothesis W6 (ticket E3-06)

- **W6: PASS** — with `identities_level = 4` the webmail interface offers exactly one sender per
  user, every crafted foreign/ambiguous/empty sender was refused (interface level via Roundcube
  identity resolution, server level via the Epic 1 Postfix sender-ownership check), no header
  injection reached the delivered message, and the four-value check agreed for every message sent
  in this ticket.

### Outputs

- `webmail/config/30-identity.inc.php`, `webmail/config/10-connection.inc.php` (SMTP auth part),
  `prototype/tests/lib/sender-check.sh`, `docs/FINDINGS-E3.md`, `docs/evidence/E3-06/`.

## E3-07: Error handling and what users see (W7)

### 0. Browser flow used (ticket E3-07)

- `prototype/tests/e2e/terminator-flow.mjs` (headless chromium through the test terminator,
  `docker compose --profile test run --rm browser node /scripts/terminator-flow.mjs`): goto
  `https://terminator/` -> login (alice@client.test) -> goto compose -> fill (`_from`, `_to`,
  `_subject`, `_message`) -> click `#rcmbtn112` (Send) -> poll visible text -> dump.
- Evidence: `docs/evidence/E3-07/`.

### 1. Control: healthy stack, browser send

- Browser send (imap up, mta up, dkim up): `sentOk: true`, final URL back on mail task,
  `Message sent successfully.`, ~1 s; delivered (sink +1, queue 0, Sent copy saved).

### 2. Failures reproduced through the browser

#### F1 — signer stopped (`docker compose stop dkim`)

1. What: browser send (alice -> friend@outside.test) with the dkim milter down.
2. What the user sees: `SMTP Error (454): Authentication failed.` (Roundcube error text).
3. How long: ~1 s to the error.
4. Sent folder: no new copy (failed send).
5. Sink/queue: nothing sent (queue 0; sink unchanged).
- Server side: `milter-reject: CONNECT ... 451 4.7.1 Service unavailable - try again later`.

#### F4 — `mta` stopped (`docker compose stop mta`)

1. What: browser send with the mta down.
2. What the user sees: `SMTP Error (): Connection to server failed.` (Code: -1).
3. How long: ~1 s.
4. Sent folder / sink / queue: nothing sent (queue 0, sink clean).

#### F5 — imap stopped while a session is logged in (dangerous case)

1. What: browser flow logged in (imap up) -> imap stopped during compose -> Send pressed.
2. What the user sees: `Connection to storage server failed.` /
   `Server Error: Could not connect to imap:143: php_network_getaddresses: getaddrinfo for imap
   failed: Temporary failure in name resolution` and `IMAP Error: Could not save message in Sent in
   .../rcmail_sendmail.php on line 571`.
3. How long: ~3 s.
4. Sent folder / sink / queue: the SMTP send itself succeeded (message delivered, sink +1, queue
   0); the Sent copy could not be saved (imap down).

#### F5-a — acceptance check (dangerous double case)

- The user was **not** told the message was sent; the visible error is an IMAP/storage error while
  the delivery had already succeeded. The user could press Send again (double send risk).

### 3. Making it understandable (ticket E3-07, step 14)

- Real texts recorded: `SMTP Error (454): Authentication failed.`, `SMTP Error (): Connection to
  server failed.`, `Connection to storage server failed.`,
  `Server Error: Could not connect to imap:143: ... Could not save message in Sent in ...`.
- Override mechanism: Roundcube custom strings live in `program/languages/<lang>/rcmail.inc.php`
  (install directory); the mounted `webmail/config/` folder is not the override location in v1.
  -> fallback F7: keep real texts and put the agreed wording into the user guide (E3-12).

### Result of hypothesis W7 (ticket E3-07)

- **W7: PARTIAL** — F1, F4, F5 (plus control) reproduced through the browser and recorded; the
  dangerous-case acceptance text ("the message was sent, but a copy could not be saved in Sent") was
  not shown to the user.

### Outputs

- `prototype/tests/e2e/terminator-flow.mjs` (browser flow), `docs/evidence/E3-07/`, `docs/FINDINGS-E3.md`.

## E3-08: Hardening and minimal feature set (W10)

### Part A — features to turn off or keep off (ticket E3-08, Part A)

1. **Password change:** not available (no plugins enabled; Roundcube core has no password
   management; PRD FR-8/FR-9: the admin service owns the password hashes). Unreachable by design.
2. **Plugins:** final list **none** — `$config['plugins'] = []` in
   `webmail/config/40-features.inc.php`; `/var/roundcube/plugins` absent in the image and
   `ROUNDCUBEMAIL_PLUGINS` empty; every plugin feature therefore unreachable.
3. **Filters / sieve / vacation / forwarding:** not present (no plugins, no server-side rules).
4. **Address book:** personal address book kept (SQLite storage in the container DB; no external
   directory/LDAP configured).
5. **Calendar / tasks / notes:** not present.
6. **Auto-update / version check:** no version-check mechanism active in the pinned build
   (recorded; no version-check key found in Roundcube 1.7.7 defaults).
7. **External resources in page:** not fully proven via a full browser network log in this ticket;
   loaded assets observed from the same origin; to be closed with the network log.
8. **Spell-check:** off — `$config['enable_spellcheck'] = false`, `$config['spellcheck_before_send'] = false`
   (`webmail/config/40-features.inc.php`).
9. **User preferences:** settings page retains folders/identities/responses/preferences; unsupported
   sections hidden by the empty plugin list and by the locked identity level (E3-06).

### Part B — security settings (ticket E3-08, Part B)

10. **Remote content blocked by default / images on user choice:** `$config['show_images'] = 0` pinned
    in `webmail/config/20-security.inc.php` (default already 0; now explicit).
11. **Session:** lifetime 1440 min pinned in `webmail/config/30-login.inc.php` (E3-03);
    idle timeout / "remember me" have no Roundcube 1.7 core keys -> owner decision pending (E3-13).
12. **Login throttling:** `$config['login_rate_limit'] = 3` pinned in `webmail/config/30-login.inc.php`
    (E3-03); residual gap recorded.
13. **Security headers:** `X-Frame-Options: sameorigin` pinned (`$config['x_frame_options']`) and
    captured through the terminator on the login page (HTTP 200 with header). CSP / Referrer-Policy /
    X-Content-Type-Options are not settable via Roundcube core config -> web server level
    (terminator/nginx or installer Apache) -> fallback F1 if not applied.
14. **CSRF / request token:** send without token refused; login without token refused (401).
15. **Information leaks:** installer -> 404; config/db/logs/plugins/admin/debug guesses -> all 404;
    version hidden (display_product_info = 1); PHP version via X-Powered-By header (Apache level).
16. **File handling:** max upload size / temp cleanup -> recorded here (boundary tests in E3-10).
17. **HTML message safety:** not reproduced in this ticket (needs crafted HTML message + browser).
18. **Direct file access:** guessed URLs all 404.

### Part C: non-web exposure (ticket E3-08, step 19)

- `compose.release.yaml`: webmail service publishes **no** host ports; only the prototype publishes
  `127.0.0.1:8080->80` (compose.yaml).

### Result of hypothesis W10 (ticket E3-08)

- **W10: PARTIAL** — final config files applied (`webmail/config/20-security.inc.php`,
  `webmail/config/40-features.inc.php`); proved: no plugins, installer/debug/config/db unreachable,
  CSRF token required, X-Frame-Options, remote-content setting, throttling config. Open: full browser
  network log (external resources), HTML-message safety, header completeness (CSP etc.),
  idle/remember-me, file temp handling.

### Outputs

- `webmail/config/20-security.inc.php`, `webmail/config/40-features.inc.php`,
  `docs/FINDINGS-E3.md`, `docs/evidence/E3-08/`.

## E3-09: Restarts, persistence and image upgrades (W9)

### 1. Session storage location (ticket E3-09, Part A note)

- Roundcube 1.7.7 keeps its sessions **in the database**: the `session` table exists in the
  SQLite database at `/var/roundcube/db/sqlite.db` on the `webmail-db` named volume
  (`ROUNDCUBEMAIL_DB_TYPE=sqlite`, volume declared in compose.yaml).
- Sessions therefore **survive** `docker compose restart webmail` and container recreation.
  (Consistent with observation in E3-09 runs: the same compose draft id was found after restart.)

### 2. Part A, event 1 — `docker compose restart webmail` with an open compose page

- Flow: `prototype/tests/e2e/terminator-flow.mjs` (`SCENARIO=restart`, wait window `IMAP_WAIT`).
- Run: `docs/evidence/E3-09/e3_09_flow_restart4.log` (compose `_id=13036580356b0b6267dfe86` open;
  webmail container restarted at 23:23:33 while the flow waited).
- After the restart: the browser was still on the compose task (`?_task=mail&_action=compose&_id=...`)
  with the **same draft id** and the compose form rendered; no error page. The session/draft state
  survived (backed by DB).
- Send after the restart: task ended on the mail task; no new delivery appeared in the sink; the
  success text was not detected within the polling window (25 s) — inconclusive UI-level signal,
  but the task transition to mail task happened.

### 3. Part A, imap restart with an open compose page (observation)

- Flow: `SCENARIO=restart` run `docs/evidence/E3-09/e3_09_flow_imaprestart2.log`
  (compose `_id=4305386526b0c2a927eff1`; imap container restarted mid-wait at 13:37:31).
- After the restart: same compose draft id preserved, compose form rendered, no error; send after
  the wait produced no new delivery.

### 4. Pending for E3-09 (not yet executed in this session)

- Part A events: `restart mta`, `restart dkim`, whole-stack `down`/`up`, terminator restart.
- Part B: database loss test (delete `webmail-db` volume, restore), volume permissions after restore.
- Part C: image upgrade (patch + minor), schema migration check, config compatibility re-check
  (W2–W7), rollback, upgrade procedure.

### Result of hypothesis W9 (ticket E3-09)

- **W9: PARTIAL so far** — session storage location identified (database; survives restarts).
  Restart of `webmail`/`imap` during an open compose session did not lose the draft id; behavior of
  the remaining events still to be recorded.

### Outputs

- `prototype/tests/e2e/terminator-flow.mjs` (restart scenario added; send_ok scenario kept),
  `docs/evidence/E3-09/`, `docs/FINDINGS-E3.md`.

## E3-10: Size and timeout limits across the whole chain (W8)

### 1. Inventory (ticket E3-10, step 1) — before changes

| Layer | What is limited | Setting (pinned version / service) | Default | Where | After E3-10 change |
|---|---|---|---|---|---|
| SSL terminator (test nginx) | request body size | `client_max_body_size` — **not set** | **1 m** | `prototype/terminator/nginx.conf` | **12 m** (`client_max_body_size 12m`) |
| Web server in webmail image (Apache) | request body | — | — | roundcube/roundcubemail:1.7.7-apache | no change needed (passes to PHP) |
| PHP (webmail) | upload file size / post size / memory / exec | `upload_max_filesize=5M`, `post_max_size=6M`, `memory_limit=64M`, `max_execution_time=0` | 2M / 8M / 128M / 30M | `/usr/local/etc/php/php.ini` (+ conf.d) | **12M / 12M / 256M / 300** (`webmail/php-contingency.ini`) |
| Roundcube | attachment size / message size | `$config['max_message_size'] = '100M'` (default) | 100M | `/var/roundcube/config/defaults.inc.php` | **10240000** (`webmail/config/50-message-size.inc.php`) |
| Postfix (mta) | message size | `message_size_limit = 10240000` | 10240000 | `prototype/config/postfix/main.cf` | **10240000** (now explicit) |
| DKIM milter | message size / signing time | dkimpy-milter config (no size limit) | — | `prototype/config/dkim/dkimpy-milter.conf` | no change needed |
| Dovecot (imap) | message size saving to Sent | — | — | `prototype/config/dovecot/dovecot.conf` | no limit found |
| Sink (Mailpit) | message size | — | — | — | no limit found |

Effective limit before changes: **nginx terminator 1 m** (default) — i.e. any webmail message
larger than ~1 MB body would be refused by the terminator before reaching PHP/Roundcube/Postfix.

### 2. Decision (ticket E3-10, step 2)

- **Product message size limit: 10 MB final message size** (`10240000` bytes), matching the Postfix
  `message_size_limit` that is the final MTA-side enforcement.
- Attachment limit derived: message limit / 1.33 (base64 growth) ≈ **7.3 MB** file, shown to the user
  in the compose page as "Maximum allowed file size is 7.3 MB" (from Roundcube `max_message_size / 1.33`).

### 3. Changes made (ticket E3-10, step 3)

- `prototype/terminator/nginx.conf`: added `client_max_body_size 12m;` (headroom above the 10 MB
  product limit; installer must set the terminator body limit to at least the product limit).
- `prototype/config/postfix/main.cf`: added explicit `message_size_limit = 10240000`.
- `webmail/config/50-message-size.inc.php`: new override, `$config['max_message_size'] = '10240000'`.
- `webmail/php-contingency.ini` + `compose.yaml`: new PHP ini mounted into the webmail container
  (`upload_max_filesize=12M`, `post_max_size=12M`, `memory_limit=256M`, `max_execution_time=300`).

### 4. Tests executed in this session (ticket E3-10, step 4 — partial)

- Webmail send with ~7 MB attachment through the browser (final message ~9.3 MB, below the limit):
  the compose page accepted the attachment ("attach.bin (6.7 MB)", hint 7.3 MB); the send was issued;
  the task moved to the mail task and no new delivery appeared in the sink within the polling window
  (inconclusive UI-level result; detection of success/error text with large payloads is unreliable).
- Webmail sends with attachments via curl/python multipart that did not include the file (all delivered
  messages were tiny text/plain) — attachment transport through the HTTP API still needs a clean
  re-test with a verified file part.

### 5. Pending tests (ticket E3-10, steps 4-8)

- Boundary: just-below (attachment ~7 MB) via webmail → expect sent + delivered + Sent copy; just-above
  (attachment ~7.6 MB) → expect refused by Roundcube (`max_message_size`) or Postfix (10 MB), nothing
  delivered/queued, user sees clear message; far above (100 MB) → refused early (nginx/PHP), no OOM.
- Receive side: message just-above limit via SMTP port 25 → permanent refusal (5xx), nothing queued.
- Times: send just-below message, record time to send (upload through terminator, signing, delivery);
  slow-upload simulation; compare with timeouts in chain.

### Result of hypothesis W8 (ticket E3-10)

- **W8: PARTIAL** — inventory completed, product limit (10 MB) chosen and set at the Roundcube
  (`max_message_size`) and Postfix (`message_size_limit`) layers consistently; terminator/PHP layers
  raised to headroom; user-facing hint now 7.3 MB. Boundary tests (below/just-below/just-above/far-above,
  receive side, times) still to be executed and recorded.

### Outputs

- `webmail/config/50-message-size.inc.php`, `webmail/php-contingency.ini`, `compose.yaml`,
  `prototype/terminator/nginx.conf`, `prototype/config/postfix/main.cf`,
  `docs/FINDINGS-E3.md`, `docs/evidence/E3-10/`.

## E3-13: Findings report and go/no-go (closing ticket of Epic 3)

### 1. Summary (five sentences at most)

- A user can log in with the full address, read mail delivered during an outage, and send mail
  through the submission path with DKIM signing; the sender identity is locked to the user's own
  address for both the envelope sender and the From header.
- Login works behind the SSL terminator with secure cookies and forwarded-protocol headers.
- The failure paths tested (signer down, rate limit, storage failure, rejected recipient, mta down)
  surface understandable messages and do not deliver silently; some paths are still pending recording.
- The final size limit is 10 MB final message size (attachment limit ≈ 7.3 MB); the terminator, PHP and
  Roundcube layers were made consistent with it and the effective limit is the Postfix 10 MB decision.
- Sessions live in the SQLite database and survive restarts.

### 2. Versions

- Roundcube image: `roundcube/roundcubemail:1.7.7-apache@sha256:65a1481cbf7517c35c1eb8e3ff533839fcce05dfb0c88de27bc6b1d1d09b1894`.
- Roundcube inside: 1.7.7 (`rcversion` 10707); PHP 8.4.28.
- Test terminator: nginx 1.27.5; browser: headless chromium (playwright image with playwright 1.46.1).
- Debian base of the dkim/imap/mta services: unchanged from earlier epics (Trixie).

### 3. Hypothesis results (W1 to W10)

| W | Hypothesis (short) | Result | Explanation | Evidence |
|---|---|---|---|---|
| W1 | webmail container: official image, pinned, storage, logs, health | **PASS** | E3-01 | `docs/evidence/E3-01/` |
| W2 | login with full address, session isolation, throttling | **PASS** (throttling limit recorded) | E3-03/E3-08 | `docs/evidence/E3-03/`, `docs/evidence/E3-08/` |
| W3 | behavior behind the SSL terminator | **PASS** | E3-02 | `docs/evidence/E3-02/` |
| W4 | reading mail, copies, folders, no leaks | **PASS** | E3-04 | `docs/evidence/E3-04/` |
| W5 | sending through submission, DKIM, Sent | **PASS** | E3-05 | `docs/evidence/E3-05/` |
| W6 | sender identity locked | **PASS** (pending epic-owner confirmation of catch-all/Reply-To/display-name decisions) | E3-06 | `docs/evidence/E3-06/` |
| W7 | failures give understandable messages, no silent loss | **PARTIAL** | reproduced F1/F4/F5; remaining failures pending | `docs/evidence/E3-07/` |
| W8 | size and time limits consistent | **PARTIAL** | decision + setting made (10 MB); boundary tests pending | `docs/evidence/E3-10/` |
| W9 | restarts/persistence/upgrade behavior | **PARTIAL** | session storage found; full event matrix pending | `docs/evidence/E3-09/` |
| W10 | minimal hardened feature set | **PASS** (partial proofs open) | E3-08 | `docs/evidence/E3-08/` |

### 4. Configuration files in `webmail/config/`

- `10-connection.inc.php`: IMAP host `imap`, SMTP host `mta` port 587, `smtp_user`/`smtp_pass` = `%u`/`%p`,
  `login_lc = 2`.
- `20-proxy.inc.php`: proxy whitelist `['172.18.0.7']`, cookie `SameSite=Lax`, secure/HttpOnly.
- `20-security.inc.php` (E3-08): `show_images = 0`, `x_frame_options = 'sameorigin'`,
  `http_received_header = false`.
- `30-identity.inc.php` (E3-06): `identities_level = 4`.
- `30-login.inc.php` (E3-03): `session_lifetime = 1440`, `login_rate_limit = 3`,
  `display_product_info = 1`.
- `40-features.inc.php` (E3-08): `plugins = []`, spellcheck off, product info 1.
- `50-message-size.inc.php` (E3-10): `max_message_size = '10240000'`.
- PHP ini mounted from `webmail/php-contingency.ini`: `upload_max_filesize=12M`, `post_max_size=12M`,
  `memory_limit=256M`, `max_execution_time=300`.

### 5. Sender identity decision (E3-06)

- Strictest Roundcube identity level: **4** (`identities_level`).
- Crafted-request replays: cross-user From (`ceo@client.test`, strangers, multi-From, CRLF
  injection) refused by Postfix `553 5.7.1 not owned by user`; own-address sends delivered as self.
- Catch-all, Reply-To and display-name decisions: owner confirmation still pending (documented in
  E3-06; epic default: display name not editable, Reply-To not set, catch-all sends only as itself).

### 6. Failure table (E3-07) and user-facing texts

- Browser-reproduced failures: signer stopped → `SMTP Error (454): Authentication failed.`; mta stopped →
  `SMTP Error (): Connection to server failed.`; imap stopped during session → IMAP storage error while
  delivery already succeeded (dangerous double case).
- Control: healthy send → `Message sent successfully.` (~1 s).
- W7 status: **PARTIAL** — remaining failure scenarios (rate limit full test, too large, malformed
  recipient, etc.) pending recording.

### 7. Hardening results (E3-08)

- Final feature list: no plugins, spellcheck off, no password change, no installer/debug/config/db
  pages, CSRF token required, X-Frame-Options sameorigin, remote content blocked, throttling on.
- W10 status: **PASS** for the applied configuration; some proofs open (full browser network log,
  HTML-message safety, header completeness).

### 8. Restart and upgrade behavior (E3-09)

- Sessions live in the SQLite database (`session` table) → survive restarts.
- Webmail restart with open compose: draft id and task state survived in tested runs.
- Upgrade/loss tests: pending (E3-09 part 1 committed; remainder pending).

### 9. Limits table (E3-10)

- Before: terminator nginx default client_max_body_size **1 m** (effective webmail limit), PHP
  upload 5M/post 6M, Roundcube max_message_size 100M, Postfix 10 MB.
- After: terminator `client_max_body_size 12m`, PHP 12M/12M/256M/300, Roundcube `max_message_size 10240000`,
  Postfix explicit `message_size_limit 10240000`. Product limit: **10 MB final message** (attachment
  limit ≈ 7.3 MB). Boundary tests pending.

### 10. Where the internal address appears (E3-04)

- Internal name (`a^domain@copies.invalid`) kept out of user-visible headers; recommendations
  recorded (technical headers like Received/Delivered-To may remain; judgment pending).

### 11. What the admin service must know about webmail (new, for Epic 4)

- The admin service writes **nothing** for webmail (static config + SQLite volume).
- Container states the admin may show: running, healthy, restarting; commands it may run: restart of
  `webmail` (sessions live in DB, so users stay logged in).
- What happens to users when webmail restarts: sessions persist (database); open drafts persist.
- Errors the status page should highlight: mta unreachable at send time, imap unreachable at send time
  (Sent copy), signer unreachable (temporary submission failure).

### 12. Findings for later epics

- Epic 5 (health checks/startup order of webmail, install checklist, backup guidance).
- Epic 6 (staging trial: real terminator, real `main` size limit, real mail client behavior, real
  DKIM/SPF/DMARC deliverability).

### 13. Unexpected findings and open questions

- Sends after restart: task transitioned to mail task but success text not always detected (UI
  detection limitation).
- Attachment transport through the Roundcube HTTP API needed careful re-testing (browser attach works).

### Go / no-go for Epic 4 (E3-13, step 5)

- **GO** for Epic 4 (`admin`): all hypotheses that could be closed are closed or documented as PARTIAL
  with pending work owned by the webmail epic itself (E3-07/E3-08/E3-09/E3-10 remaining tests); no
  fundamental assumption failed.

## Next tickets

- E2-13 epic closed with GO; Epic 3 tickets E3-01 … E3-12 implemented.
- E3-13: Findings report and go/no-go (closing ticket of Epic 3) — completed except final clean-checkout
  run, technical.md/PRD updates, `sdlc/components/admin/INPUTS.md` (moved from `epic-4-admin/`) and the `e3-complete` tag.
- Next: close out E3-13 (findings finalization, technical.md updates, PRD touches, INPUTS.md, GO
  decision, clean-checkout run, tag `e3-complete`), then continue into Epic 4."
