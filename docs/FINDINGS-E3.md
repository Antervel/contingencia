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

## Next tickets

- E3-02: behavior behind the SSL terminator (test terminator, W3).
- E3-03: login with the full address and session isolation (W2).
