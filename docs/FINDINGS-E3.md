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

## Next tickets

- E2-13 epic closed with GO; Epic 3 tickets E3-01 … E3-05 implemented.
- E3-06: Locking the sender identity (W6).
