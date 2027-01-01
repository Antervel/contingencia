# Epic 5 findings: hardening and packaging

Results and decisions of Epic 5, one section per ticket. The hypotheses P1 to
P11 are summarised by ticket E5-15.

## Test environment (all tickets)

The epic asks for a clean test host and a second "outside" host. Until they
exist, the work runs on the development laptop (Windows 11, Docker Desktop,
Git Bash), with Linux containers standing in for the Linux tools (the settings
check runs in the dkim image as a normal user). Evidence that needs the real
hosts (a reboot, a port scan from outside, a clean-host install) is marked
**pending: test host**.

## E5-01: Install-time configuration and secrets

### 1. Inventory of the install-time settings

`install/.env.example` holds every variable; `install/lib/validate.sh` checks
them (called by `install/preflight.sh --only-config`, later by `install.sh`).

| Variable | Meaning | Used by | Default | Allowed values | Required | Changeable later | Effect of a wrong value | From |
|---|---|---|---|---|---|---|---|---|
| `COMPOSE_PROJECT_NAME` | Prefix of every container and volume | Compose; `admin` (`CONTINGENCY_PROJECT`) | none | `[a-z0-9][a-z0-9_-]*` | yes | **no** (fixed) | a second empty appliance; admin cannot find its containers | E4-01 |
| `CONTINGENCY_INTERNAL_DOMAIN` | The internal mailbox domain L | `admin` | none | a domain name (state rules), reserved TLD recommended | yes | **no** (fixed) | copies sent to a real domain; every internal name changes | E1, E4-01 |
| `CONTINGENCY_TAG` | The release to run | every built image | none | version or full commit hash, not `latest` | yes | yes (upgrade, E5-09) | cannot pull, or an unpinned image | E1-13 |
| `CONTINGENCY_PUBLIC_HOSTNAME` | The appliance's public host name | `admin` (initial administrator from the password file) | none | a host name | yes | in the admin interface after the first start | others distrust the appliance | E4-11 |
| `CONTINGENCY_SMTP_BIND` | Host address:port receiving mail | Compose (`mta` port 25) | none (a wrong default is dangerous) | IP:port | yes | yes | mail refused or never arrives | E1, E5-01 |
| `CONTINGENCY_WEBMAIL_BIND` | Host address:port for the web terminator | Compose (`webmail` port 80) | none | IP:port | yes | yes | webmail unreachable or exposed without TLS | E3-01, E5-01 |
| `CONTINGENCY_TRUSTED_PROXY` | The web terminator's address | `webmail` (`20-proxy.inc.php`) | none (was `terminator` in the prototype) | one IP address | yes | yes | all users seen at the terminator's address | E3-02 |
| `DOCKER_GID` | Group of the Docker socket | Compose (`admin` `group_add`) | none (was `978`) | number | yes | yes | admin cannot reach the containers | E4-01 |
| `CONTINGENCY_TLS_CERT` | Mail TLS certificate (PEM chain) | `mta` (read-only mount; used from E5-04) | none | readable file, names the host, valid | yes | yes (renewal) | TLS fails (E5-04) | E1, E5-04 |
| `CONTINGENCY_TLS_KEY` | Its private key | `mta` only (read-only mount) | none | readable by owner only, matches the certificate | yes | yes (renewal) | TLS fails | E5-04 |
| `CONTINGENCY_ADMIN_BIND` | Host address:port of the admin interface | Compose (`admin` port 8080) | `127.0.0.1:8080` | IP:port | no | yes | interface exposed or unreachable | E4-01 |
| `CONTINGENCY_SECRETS_DIR` | Folder of install-time secret files | `admin` only (read-only mount) | `./secrets` | existing folder | no | yes | no initial administrator (setup code instead) | E4-11, E5-01 |
| `CONTINGENCY_MESSAGE_SIZE_LIMIT` | Largest message in bytes | `mta` (`message_size_limit`), `webmail` (`max_message_size`, PHP upload and post limits) | `10240000` | number (1 MB to 100 MB expected) | no | yes | messages refused, or one layer decides first | E3-10 |
| `CONTINGENCY_LANGUAGE` | Default webmail language | `webmail` (`55-language.inc.php`) | browser's | language code (`en_US`) | no | yes | wrong language shown | E3-10 |
| `TZ` | Time zone of container logs | every service | `UTC` | a zone name | no | yes | log times harder to compare | E5-01 |
| `CONTINGENCY_LOG_LEVEL` | Admin log detail | `admin` | `info` | error, warn, info, debug | no | yes | too little or too much logging | E4-01 |

Not install-time settings, recorded here on purpose:

- **The address of `main`, the DKIM selector, the queue lifetime, the recipient
  policy, the sending rate**: set in the admin interface at the first start
  (setup page), changed there later (E4-11). With the initial password file,
  defaults are used and the operator checks the Settings page.
- **Resource limits, log limits, restart policies**: in `compose.release.yaml`,
  ticket E5-02.
- **The selector**: an admin setting, fixed once the first domain exists (E4-11).
- **The fixed container-internal values** (`CONTINGENCY_DATA_DIR`,
  `CONTINGENCY_KEYS_DIR`, `CONTINGENCY_BIND`, `CONTINGENCY_DOCKER_SOCKET`,
  `CONTINGENCY_ADMIN_PASSWORD_FILE`): written in the Compose file, not settings.

### 2. One source of truth

- **Message size**: was in three places (Postfix `message_size_limit` in the
  image, Roundcube `max_message_size`, PHP `upload_max_filesize` and
  `post_max_size` at 12M). Now one variable: `mta/apply-settings` sets
  `message_size_limit` at start, the webmail reads it with `getenv`, PHP with
  `${CONTINGENCY_MESSAGE_SIZE_LIMIT}` in its ini file. The **web terminator**
  (the client's) cannot be derived: the installation guide tells the installer
  to allow at least that request size (E5-13), and the verification script
  (E5-08) is to check it.
- **The public host name**: an install-time variable for the initial
  administrator only; afterwards the admin setting is the source (the mta's
  `myhostname` comes from it through `settings.cf`). Recorded reason: the
  setting must be changeable in the interface; the variable is only a seed.
- No other value is defined in two places.

### 3. Secrets design

- **Initial administrator password**: a file `admin-password` in the secrets
  folder (`CONTINGENCY_SECRETS_DIR`, default `./secrets`), bind-mounted
  read-only into `admin` only at `/run/secrets/contingency`. Decision: a folder
  mount instead of a Compose `secrets:` entry, because the installer deletes the
  file after the first start, and a Compose secret whose file is gone stops
  every later `docker compose up`. A missing file means the one-time setup code
  (admin change in `main.rs`). The file is owned by uid 9999 (the admin user),
  mode 0400; the check refuses a world-readable file and warns when the file
  still exists on an installed appliance.
- **TLS private key**: mounted read-only into `mta` only. The check refuses a
  world-readable key and warns on a group-readable one.
- **No secret in variables**: the check refuses a `*PASSWORD*`, `*SECRET*` or
  `*TOKEN*` variable and any key material in the settings file.
- **Leak inspection** (sentinel `SENTINEL-E5-01-initial-pass` as the initial
  password, release stack with the test overlay, first start from the file):
  the rendered Compose file, the environment of every container, `docker
  inspect` of every container, the process lists of every container, all logs,
  and the image histories: **0 occurrences** of the sentinel and of `PRIVATE
  KEY` (`docs/evidence/E5-01/`).

### 4. Compose integration

- `compose.release.yaml` is now production only: every value from the settings
  file, required values with Compose's `${VAR:?message}` (a missing one stops
  Compose with the variable's name and where to look), each container given
  only the variables it uses, bind mounts of the certificate, key and secrets
  folder with `create_host_path: false` (a wrong path stops the start instead of
  creating an empty folder), port 25 the only mail port published (587 and 143
  stay inside the network), the webmail published for the terminator, its PHP
  limits file mounted (missing from the release before).
- `compose.test-overlay.yaml` (named `compose.release-test.yaml` until E5-02): the test overlay (fixture seed, fake `main`
  pinned to `axllent/mailpit:v1.21.8` instead of `latest`, test DNS and
  verifier, loopback test ports). `install/test.env`: the test values. The CI
  test gate and the scenario suite use both (`COMPOSE_FILE` may now list files
  separated by `:`; `STACK_ENV_FILE` names a settings file).

### 5. Prototype-only settings (also the list for E5-02)

| Setting | Where now | Reachable from production? |
|---|---|---|
| Test ports 2525/5587/1143 (mta, imap), 2526/8025 (sink), 18080 (admin), 8080 (webmail), 8443 (terminator) | `compose.yaml`; 5587/1143 in the test overlay | no (production publishes only the three settings) |
| The `test` profile (dns, verify, terminator, browser) | `compose.yaml`, test overlay | no |
| The fixture seed (`config-init`, `prototype/config/generated`, `prototype/keys`) | `compose.yaml`, test overlay | no |
| The throwaway DKIM keys (`prototype/keys`) and test certificate (`prototype/tls`) | prototype folders | no (only the overlay and `install/test.env` name them) |
| The fake `main` (Mailpit) | test overlay | no |
| The test DNS (`use-test-dns`, dnsmasq) | `verify`, `dns` | no |
| The `main` transport port 1025 (the sink's port) | `admin` renderer | **yes: open item** (the address of `main` has no port, INPUTS section 5) |
| Default `DOCKER_GID` 978, `CONTINGENCY_TAG` `latest`, trusted proxy `terminator` | removed from the release file | no |

### 6. Defect found: the signer stopped on a new installation

Starting the release stack with an initial password file (an administrator
with no domain yet) made the start-up reconcile write an **empty key table**;
dkimpy-milter cannot read an empty table, stopped, and was restarted in a loop.
Every new installation, from the password file or from the setup code, would
have had no signer until its first domain. Fix (`dkim/entrypoint.sh`): with no
signing domain, the milter starts without the key and signing tables and signs
nothing. Checked: the signer stays healthy with no domain, then the first
domain added through the interface (scenario 71 on the release stack) gets its
key, the signer restarts with it, mail relays to `main`, and the domain deletes
cleanly.

### 7. Acceptance status

| Criterion | Status |
|---|---|
| Inventory complete and traceable | done (section 1) |
| `.env.example` complete; the required-only copy passes validation and starts the stack | validation: done; start: done on the laptop with the test overlay; **pending: test host** (production file alone needs the start from empty volumes, E5-02) |
| Validation rejects the eleven listed cases with a message naming the variable | done: 18 cases (`install/tests/test-validate.sh`, also in CI) |
| No value in two places without a reason and a check | done (section 2; the terminator check is E5-08) |
| Secret-leak inspection finds nothing | done (section 3) |
| Three post-install changes work as documented | done (section 8) |

### 8. Changing a setting after install

For every changeable setting: edit `.env`, check it
(`install/preflight.sh --env .env --only-config`), then
`docker compose -f compose.release.yaml up -d`. Compose recreates only the
containers that use the changed value; mail waiting in the queue stays in the
`queue` volume. Then check the Status page of the admin interface ("No problems
found").

| Setting | Containers recreated | How to verify |
|---|---|---|
| `CONTINGENCY_TAG` | all built images | the upgrade procedure (E5-09) |
| `CONTINGENCY_SMTP_BIND`, `CONTINGENCY_WEBMAIL_BIND`, `CONTINGENCY_ADMIN_BIND` | `mta`, `webmail`, `admin` | `docker compose port <service> <port>`; connect from the intended network |
| `CONTINGENCY_TRUSTED_PROXY` | `webmail` | `docker compose exec webmail printenv CONTINGENCY_TRUSTED_PROXY` |
| `CONTINGENCY_TLS_CERT`, `CONTINGENCY_TLS_KEY` | `mta` | checksum of `/etc/contingency/tls/fullchain.pem` in `mta`; the TLS handshake (E5-04) |
| `CONTINGENCY_MESSAGE_SIZE_LIMIT` | `mta`, `webmail` | `postconf -h message_size_limit` in `mta`; the webmail's PHP upload limit |
| `CONTINGENCY_LANGUAGE`, `TZ`, `CONTINGENCY_LOG_LEVEL` | the containers using them | the webmail login page; log times; the admin log |
| `DOCKER_GID`, `CONTINGENCY_SECRETS_DIR` | `admin` | the Status page shows the components |
| `CONTINGENCY_PUBLIC_HOSTNAME` | `admin` (no effect after the first start) | change it on the Settings page instead |

Tested on the running release stack (`docs/evidence/E5-01/post-install-changes.txt`):
a new certificate path (the mounted file's checksum changed to the new
certificate's, then back), a new terminator address (192.0.2.20 to 192.0.2.21
in the webmail), and a new message limit (10240000 to 20480000 in Postfix, the
PHP upload limit and Roundcube at once). In each case only `mta` and `webmail`
were recreated, and restoring the old values brought the old state back.

### 9. Defect found and owner decision: mail to main bounced on "host not found"

The full scenario suite on the release stack failed scenarios 02 and 05 (mail
queued while `main` is down, then delivered when it returns). With the `main`
container stopped, the Docker DNS answered "host not found" for `main`; Postfix
treats that answer as permanent and **returned the mail to its sender**
(`dsn=5.4.4 ... Name service error for name=main type=A: Host not found`). The
earlier runs passed only because the lookup happened to fail temporarily. In
production the same happens if the name of `main` stops resolving.

Owner decision (2026-12-20, "Never bounce"): the `relay` transport, the one
that delivers to `main`, runs with `soft_bounce=yes` (`master.cf`). Every
permanent error on that path is retried until `main` accepts the mail or the
queue lifetime ends; nothing is returned to the sender earlier. Accepted
trade-off: a real refusal by `main` (an unknown user there) also waits until
the end of the queue lifetime instead of returning at once; it is visible in
the queue on the Status page. With the change, scenarios 01, 02, 03 and 05
pass.

### 10. The scenario suite on the release stack

- First run: 80 checks passed; failures in scenario 26 (it raised the size
  limit and restarted the mta, which now applies the configured limit again; it
  reloads instead) and in the admin scenarios (a fresh test stack had no
  administrator: the test seed now also copies a fixture state,
  `prototype/config/state`, with the test DNS's selector `backup`).
- Last full run: 103 checks passed, 2 scenarios failed (02 and 05, the defect
  of section 9); after the fix both pass when run again.
- Pending: one full run on the final images, in CI.

## E5-02: Production Compose definition: order, health, restart, limits

`compose.release.yaml` is the final production definition: health-based start
order, health checks that run a real operation, restart policies, stop grace
periods, memory, swap and process limits, log rotation, named volumes and the
three published ports. The test parts live only in `compose.test-overlay.yaml`
(renamed from `compose.release-test.yaml`). Scripts:
`prototype/tests/e5-02/health-breaks.sh` (P2) and
`prototype/tests/e5-02/restart-stop-limits.sh` (parts B and C);
`install/tests/test-compose.sh` checks the rendered definition (CI job
`installer-kit`).

### 1. Defect found: a new installation started without configuration

On empty volumes, `admin` wrote no generated file until the setup page or the
first apply: `dkim` stopped (no configuration file), and `mta` and `imap` ran
with missing tables while their port-only checks said **healthy**. Fix:
before it listens, `admin` writes every missing generated file from the
current state, or from the empty state (setup defaults, no domain, no user)
when no state exists yet (`admin/src/apply/bootstrap.rs`). Existing files are
never touched (that is the reconcile's job). The mail services wait for
`admin` to be healthy, so `mta` never accepts mail before the configuration of
the empty state is in place.

### 2. Start-up order and health checks

Order: `admin` → `imap` and `dkim` → `mta` (needs both) → `webmail` (needs
`imap` and `mta`), each `depends_on: condition: service_healthy`.

| Container | Check (a real operation) | Interval / timeout / retries | Start period (start interval) |
|---|---|---|---|
| admin | `admin healthcheck`: the health route answers `ok` only when every generated file exists and the state files are valid (else 503) | 15s / 6s / 3 | 20s (2s) |
| imap | user file readable; `doveadm user` lookup answers (not found counts as an answer); IMAP greeting `* OK` | 30s / 10s / 3 | 30s (2s) |
| dkim | every key of the loaded key table readable by the milter's user; a real milter negotiation (`SMFIC_OPTNEG`) on 8892 | 30s / 10s / 3 | 30s (2s) |
| mta | every table present and read without error (`postmap -q`, error output empty); SMTP greeting `220` on 25 | 30s / 10s / 3 | 30s (2s) |
| webmail | the login page is served with its form (`name="_user"`), not an error page | 30s / 10s / 3 | 30s (2s) |

Measured start times (laptop, empty volumes,
`docs/evidence/E5-02/empty-volume-start.txt`): `admin` healthy 2.1 s after its
start, `imap` and `dkim` 2.2 s, `mta` 4.5 s, `webmail` 4.5 s; **all healthy
18.7 s** after `docker compose up -d`. The start periods leave a margin of 4
to 10 times for slower hosts; the start interval (2 s) makes the first healthy
state quick without frequent checks later. Detection time of a failure: up to
interval × retries + timeout, measured 42–99 s (the table below). The checks
run inside the containers (the scripts are in the images), so a check needs
nothing from the host.

The admin health route is no longer logged at `info` when it answers `ok`
(one line every 15 s was noise); an unhealthy answer still is. The mta check
leaves one connect/disconnect pair in the mail log every 30 s (accepted, see
section 7).

### 3. P2: every break turns the check unhealthy (`docs/evidence/E5-02/health-breaks.md`)

| Break | Container | To unhealthy | After repair |
|---|---|---|---|
| invalid state file (`mail.toml`) | admin | 42 s | healthy 15 s |
| a generated file missing | admin | 47 s | healthy 13 s |
| process frozen (SIGSTOP) | admin | 59 s | healthy 13 s |
| user file missing | imap | 87 s | healthy 28 s |
| authentication process frozen | imap | 95 s | healthy 25 s |
| master process frozen (no greeting) | imap | 96 s | healthy 26 s |
| a signing key missing | dkim | 67 s | healthy 31 s |
| milter frozen | dkim | 87 s | healthy 31 s |
| a table missing | mta | 83 s | healthy 31 s |
| a malformed table line | mta | 99 s | healthy 30 s |
| server frozen (no greeting) | mta | 84 s | healthy 30 s |
| web server frozen | webmail | 97 s | healthy 30 s |
| database unreadable (error page) | webmail | 97 s | healthy 29 s |

Three results of the first run were investigated (fallback F2):
- a missing key stayed healthy because the break script moved `*.private`
  files; the keys are `*.key`. Script fixed; the check was right.
- an unreadable table (`chmod 000`) stayed healthy, and that is correct:
  Postfix reads its tables as root before dropping privileges, and mail kept
  flowing. It showed that the mta check's exit-status test could not see table
  errors (`postmap` exits 1 for both "not found" and "fatal"): the check now
  fails on any error output, and the break became a malformed table line.
- the imap times of the first run were wrong: with the authentication
  process frozen, `timeout 5` stopped the stuck `doveadm` lookup politely and
  it did not stop, so the script's own call of the check hung (and each Docker
  check would have left a stuck lookup behind, against the process limit).
  The check now kills it (`timeout -k 1 5`); the imap breaks were run again.

"Fill the volume" is left to E5-06 (disk full). Blocking a port has the same
effect as a frozen server here (no greeting), which is what the frozen breaks
test.

### 4. Dependents wait (`docs/evidence/E5-02/order-powerloss.txt`)

- `admin` broken (invalid state file) at start: `imap`, `dkim`, `mta` and
  `webmail` stay **created**, never started; `docker compose up` stops with
  "dependency failed to start: container …-admin-1 is unhealthy". Repaired:
  all healthy.
- `dkim` broken (its key missing) at start: `admin` and `imap` healthy, `mta`
  and `webmail` stay created. Repaired: all healthy.
- No dependent crash-loops while it waits: it is simply not started.

### 5. Restart and stop (`docs/evidence/E5-02/restart-stop.txt`)

- Policy: `restart: unless-stopped` for all five. None of them does a data
  operation that is unsafe to repeat after a crash: `admin` finishes or rolls
  back an interrupted apply from its journal (E4-09), the others only read
  configuration, and the queue and mailboxes are crash-safe on disk.
- A crash (the main process killed from the host): each container is
  restarted by Docker and healthy again in 2–5 s. Note: `docker kill` is a
  **manual stop** for Docker and is never restarted; a crash has to be
  simulated by killing the process outside Docker.
- Crash loop (mta with an invalid size limit): Docker restarts it with a
  growing delay (6 restarts in 10 s, 10 in 90 s). The status page now names
  the loop: "The mta component is not healthy. It restarted 10 times: it may
  be in a restart loop." (before, a restart count was shown only for a healthy
  component). The check script of E5-07 reports the same count.
- Stop times measured with `docker compose stop`: webmail 2.6 s, mta 1.5 s,
  dkim 2.6 s, imap 1.3 s, admin 1.3 s, all exit code 0. Grace periods set with
  a wide margin: admin 30 s (E4-09), mta 30 s, imap 20 s, dkim 10 s, webmail
  10 s.
- No queued mail lost: 3 messages queued with `main` down survived
  `stop`/`start` and `down`/`up`, and were delivered when `main` came back.

### 6. Reboot and power-off

Laptop stand-in for a power-off: all five main processes killed at once. The
stack was all healthy again **14 s** later by itself, the reconcile of `admin`
ran ("reconcile at start"), the queued message survived and was delivered,
and the mailbox copy was there.

Pending: test host: a clean reboot and a VM power-off, with the cold start
time. Note for that test: after a reboot Docker restarts the containers
itself and does **not** apply `depends_on`. That is safe here because the
configuration is already on the volume (the bootstrap only matters on a new
installation) and the reconcile of `admin` waits until the mail services are
healthy.

Seen once, not reproduced: in the first kill test the webmail container
stayed exited after its crash (restart count 0); the repeated test restarted
it in 5 s. To repeat on the test host.

### 7. Limits, logs, ports and volumes (`docs/evidence/E5-02/queue-limits-logs.txt`)

- Provisional limits (to be finalised by E5-07): memory admin 256 MB, imap
  512 MB, dkim 256 MB, mta 512 MB, webmail 512 MB; processes 128, 512, 128,
  512, 256. `memswap_limit` equals the memory limit: without it a host with
  swap lets a container use twice its limit (found on the laptop: a 400 MB
  allocation in the 256 MB dkim container was not stopped).
- Memory test: a process over the dkim limit was killed by the kernel
  (`OOMKilled=true`); dkim stayed healthy and no other container restarted.
  With a process using 700 MB inside the mta while mail arrived, all 5
  messages were accepted and reached `main`; nothing was lost.
- Logs: `json-file`, 10 MB × 5 files per container. A 120 MB flood through
  the mail log left 46.8 MB on disk (5 files). History kept: about 290,000 mail
  log lines per container, several weeks at normal traffic. This is the log
  retention of the epic (a longer history needs the host's own log
  collection, documented in E5-13).
- Ports: exactly three published, each to its configured address: 25 (mail),
  80 (webmail), 8080 (admin, default 127.0.0.1). No host network, no privileged
  container, no build section, no prototype service or mount: checked on the
  rendered definition by `install/tests/check_compose.py` (the test overlay is
  refused by the same check).
- Volumes: explicit names `<project>_config`, `_dkim-keys`, `_mail`, `_queue`,
  `_webmail-db` (the names Compose used before, so an existing installation
  keeps its data), each with its backup relevance in a comment. `down` keeps
  them; the file warns never to use `down -v`.
- Pinned images: the release images by the pinned tag (preflight refuses
  `latest`, the check script refuses an unpinned tag), Roundcube by digest.
  Pinning the release images by digest too is done when the release is cut
  (E5-09).
- Found for E5-03: the webmail database file is world-writable
  (`rw-r--rw-`, owned by root) as the upstream image creates it.

### 8. Acceptance status

| Criterion | Status |
|---|---|
| P1: empty volumes → all healthy in order, no manual step | PASS (18.7 s, laptop) |
| P1: back by itself after a reboot and a power-off | Power-off stand-in PASS (14 s); **pending: test host** for the real reboot and power-off |
| P2: every break unhealthy, every repair healthy | PASS (13 breaks, 5 containers) |
| Dependents wait (delayed and broken starts) | PASS |
| A killed container restarts; a crash loop is a visible condition | PASS |
| `stop` and `down` lose no queued mail | PASS |
| A memory-limit hit loses no mail, others unaffected | PASS |
| A log flood stays within the limit | PASS |
| Exactly the three ports, at the configured addresses | PASS (rendered definition); the outside scan is E5-05 |
| The scenario suite on the production definition + overlay | see section 9 |

### 9. The scenario suite on the production definition

Full run on `compose.release.yaml` + `compose.test-overlay.yaml` with the
E5-02 images: **103 checks passed**; scenarios 02 and 05 failed. Cause: a race
in the scenarios, not in the stack. They flushed the queue the instant `main`
was started, before it listened; the failed attempt put the message on the
retry timer, longer than the scenario waits. They (and 12 and 13) now wait for
`main` to answer before the flush (`start_main_and_flush` in
`prototype/tests/lib/mail.sh`); 02 and 05 then pass. The same race explains
why they failed in the E5-01 full run after the soft-bounce fix.

## E5-03: Container hardening and the audit script

All five containers drop every capability and add back only what an operation
measurably needs, forbid new privileges, and run with a read-only root and
sized memory file systems for the writable paths. The rules, the reason for
each capability and path, and the exceptions are in `docs/HARDENING.md`; the
audit `install/audit-hardening.sh` checks the running stack against them.
Evidence: `docs/evidence/E5-03/`.

### 1. Capabilities: each one removed in turn (`cap-minimum.txt`, `mta-fresh-queue.txt`)

`prototype/tests/e5-03/cap-minimum.sh` starts each container without one
capability of its set and runs a short functional check (health, mail flow,
IMAP login and delivery, helpers, reload, clean stop; the webmail smoke test).

| Container | Kept | Removed after the test |
|---|---|---|
| admin | none | — (runs as 9999, no capability ever needed) |
| imap | CHOWN DAC_OVERRIDE SETGID SETUID SYS_CHROOT | KILL |
| dkim | CHOWN DAC_READ_SEARCH SETGID SETUID | — |
| mta | CHOWN DAC_OVERRIDE FOWNER SETGID SETUID SYS_CHROOT | KILL |
| webmail | CHOWN SETGID SETUID | KILL |

- **A test on an existing volume is not enough.** The first run reported
  CHOWN, DAC_OVERRIDE and FOWNER as unneeded in `mta`. On a **new** queue
  volume, Postfix's start check fails without CHOWN or DAC_OVERRIDE. With a
  **missing queue folder** (partial restore), it re-creates the folder but,
  without FOWNER, leaves it mode 0755 instead of 0700. All three stay, with
  these reasons.
- **KILL**: without it, root really cannot signal the children of other users
  (`kill -0`: "Operation not permitted"). But no operation fails: start, mail,
  Dovecot reload, Apache graceful restart, idle connections, stop (exit 0 in
  3 s). These servers steer their children through pipes. Removed from all
  three, with what to watch for (`docs/HARDENING.md`, section 3).
- `dkim` gains DAC_READ_SEARCH (not in Docker's default set) and loses the
  broader DAC_OVERRIDE: the milter reads its keys as root before switching
  user, and drops its groups when it does.
- In total, 14 − 0, 14 − 5, 14 − 3 (+1), 14 − 6 and 14 − 3 of Docker's default
  capabilities remain removed (admin, imap, dkim, mta, webmail).

### 2. Read-only root, no new privileges, users, limits, mounts

- No container needs new privileges; none needs a writable root. The writable
  paths are memory file systems with a size (table in `docs/HARDENING.md`).
- **mta**: `/etc/postfix` is a memory file system, filled at every start from
  the image's copy (`mta/start`), then the appliance settings are applied.
  A change made by hand inside the container is therefore lost at the next
  restart (intended). Scenario 07 changed the restrictions with `postconf -e`
  and then restarted the container, which now undid its own change; it now
  reloads instead.
- **webmail**: the image's entrypoint copies and rewrites Roundcube at every
  start, which a read-only root forbids. It is replaced by `webmail/start.sh`,
  `webmail/config.inc.php` and `webmail/apache-site.conf`: Apache serves the
  image's read-only copy, the session key is per start (in memory), and the
  web installer is refused (403). The unused `ROUNDCUBEMAIL_DB_TYPE` variable
  is removed.
  **Input for E5-09:** the release bundle must carry `webmail/` (the three
  new files, `config/` and `php-contingency.ini`) next to the compose file.
- **Users** (`process-users.txt`): every process that serves a network
  request runs as a normal user (`smtpd` as postfix, `imap-login`/`auth` as
  Dovecot's users, the milter as dkimpy-milter, Apache workers as www-data,
  admin as 9999). The masters start as root: the documented exception.
- **Open files**: the runtime default (1,048,576) is far above what the
  servers use; no limit set. Process limits: E5-02's values kept.
- **Mounts**: the exact list per container is in the audit. Config volume
  read-only except in admin; keys volume only in dkim (read-only) and admin;
  socket only in admin; host files only the certificate, key and secrets
  (read-only) and the webmail configuration files (read-only).
- **Environment** (`container-env-names.txt`, names only): no secret; each
  container has only its own variables.

### 3. Defect found: the hardened webmail looped on its second start

The first start (empty volume) was fine. On every later start, the start script
changed the mode of the database file that it had given to `www-data`; root
without FOWNER may not, so the container restarted forever. Every hardened run
before had started from empty volumes. Fix: the mode is set as the file's owner.
Checked: restart, stop/start of the whole stack, and an upgrade from the old
root-owned, world-writable database file (it becomes `www-data`, 0600).
Lesson for the remaining tickets: a hardened container is tested on its
**second** start, not only on its first.

### 4. Images (`docs/HARDENING.md`, section 6)

| Image | Before | After | Removed |
|---|---|---|---|
| admin | 146 MB | 130 MB | `ca-certificates`, explicit `bash` |
| dkim | 205 MB | 181 MB | `iproute2`, `procps`, explicit `bash` |
| mta | 199 MB | 184 MB | `dnsutils` |
| imap | 215 MB | 205 MB | nothing (fresh base only) |

The shell, core tools and package manager are kept: the operator guide's
emergency chapter runs commands inside the containers.

### 5. Bill of materials and scan (`sbom/summary.txt`)

`release/sbom-scan.sh` (pinned Syft 1.58.0 and Grype 0.124.0): an SPDX file,
all findings and the findings with a fix, per image. CI job `scan` runs it on
every build and keeps the files as the `sbom-and-scan` artifact (E5-09 attaches
them to the release). Report-only; the repository variable `SCAN_BLOCKING`
(`high` or `critical`) makes it fail on such a finding that has a fix.

| Image | Critical | High | High or critical with a fix |
|---|---|---|---|
| admin | 2 | 60 | 0 |
| mta | 2 | 78 | 0 |
| imap | 2 | 79 | 0 |
| dkim | 6 | 88 | 0 |
| webmail (upstream 1.7.7-apache) | 38 | 311 | 61 |

- **Our images: no fixable finding after a fresh build.** Built from the
  layer cache, they had 6 to 24 each (openssl, glibc, shadow): the cache had
  frozen the packages of the day the layer was first built. CI now pulls the
  base on every build and, weekly, builds without the cache (schedule job).
  The remaining findings have no fix in Debian ("won't fix" or not yet fixed).
- **Accepted for now**: the webmail image's 61 (openssl, apache2, glibc in
  the upstream base). Proposal for the owner: move the digest pin to the
  newest upstream image of the series at each release (E5-09), and rescan.
- **Owner decisions (open)**: whether a finding blocks a release (switch
  implemented, default report-only); the maximum age of a release's base image
  (proposal: 30 days, met by the weekly fresh build).

### 6. The audit (`audit.txt`, `audit-breaks.txt`)

`install/audit-hardening.sh`: 86 checks on the production definition, all
PASS. Read-only (`docker inspect` and `docker ps`), no value printed.
`install/tests/test-audit.sh` breaks one rule at a time (extra capability,
writable root, extra mount, extra port, socket in mta, privileged, extra
writable path, unpinned tag): each fails with the container and the rule,
and the audit passes again after each repair (10 of 10). The static check
`install/tests/check_compose.py` refuses the same weakenings in the rendered
definition before anything runs (5 break cases in `test-compose.sh`). CI runs
the audit and its breaks on the production definition alone after the suite.

### 7. Acceptance status

| Criterion | Status |
|---|---|
| P3: minimal capabilities, no new privileges, read-only root, limits, mounts; whole suite passes | **PASS** (section 8) |
| Every capability, writable path and exception has a written reason | PASS (`docs/HARDENING.md`) |
| The audit passes, and fails for each deliberate break | PASS (86 checks; 8 breaks) |
| Image contents reduced, sizes and removals recorded | PASS |
| A bill of materials per image, stored with the release | PASS (CI artifact; release attachment in E5-09) |
| Scan results and accepted findings recorded; switch report-only | PASS (section 5); blocking threshold is the owner's decision |
| No container privileged, on the host network or with devices | PASS (audit) |
| Drills with the hardening applied | E5-02 drills and health breaks PASS (section 8); E5-12 on the test host: **pending: test host** |

### 8. The suite, the drills and the health checks with the final hardening

- **Scenario suite** (`suite.txt`), production definition + test overlay,
  final capability sets: **107 checks passed, all scenarios passed** (P3).
  Webmail smoke test: 4 of 4.
- **E5-02 drills** (`drills.txt`): kill and restart of every container, crash
  loop shown on the status page, clean stop of each (0.7 to 1.8 s, exit 0),
  queue kept across stop/start and down/up, memory-limit hit without loss,
  log flood within the limit: 24 of 24.
- **E5-02 health breaks** (`health-breaks.md`, `health-breaks-rerun.md`): 13
  of 13 detected. On the first run, four breaks (frozen Dovecot auth, frozen
  smtpd, frozen Apache, unreadable webmail database) seemed to be missed. The
  checks were right: the **test** signalled and changed files as root inside
  the container, which the hardening now forbids (no KILL, no FOWNER), so
  the breaks never happened. The test now uses `docker exec --privileged` for
  those commands, and its database repair restores 0600 (it restored the old
  world-writable 0646). The imap check's message for a killed lookup is clean
  again (bash printed a "Killed" job line before it).
- Not covered on the laptop: certificate renewal (E5-04), backup and restore
  (E5-06) and the drills on a production-like host (E5-12). Each must run with
  this hardening.

## E5-04: Mail TLS and port 25 hardening

Port 25 now offers TLS with the installer's certificate. The appliance uses TLS
towards `main` and the world when offered, and towards `main` it can require
TLS with verification. A hook replaces the certificate under traffic without
losing mail. Port 25 has a short, conservative set of protections, each weighed
against losing real mail. Settings and reasons: `docs/MAIL-TLS.md`. Evidence:
`docs/evidence/E5-04/`.

### 1. Defects found

- **The internal domain was injectable from the internet (security).** The
  E1-12 fix (refuse `…@copies.invalid` as a recipient on port 25) was
  applied by scenario 07 itself during the test and removed afterwards. The
  shipped `main.cf` never had it. Anyone could deliver into a mailbox's copy
  folder. Now `smtpd_recipient_restrictions` refuses the internal domain
  (and its subdomains) on port 25 and on submission. Scenario 07 now tests
  the shipped settings instead of applying them.
- **The mta ignored `CONTINGENCY_INTERNAL_DOMAIN`.** `virtual_mailbox_domains`
  was fixed at `copies.invalid` in the image. With any other value, the
  admin service renders copy addresses the mta does not deliver: copies
  would wait in the queue, and the protection above would not apply. The
  variable is now passed to the mta. `mta/start` sets the delivery domain
  and writes the refusal table from it.
- **Mail for the host name sat in the queue for 100 days.** With
  `mydestination = backup.client.test`, mail for `postmaster@` or `root@`
  the host name was accepted. The container has no local mailboxes, so the
  mail waited for the whole queue lifetime (`alias database unavailable`,
  measured). That made it an easy way to fill the queue.
  `mydestination` is now empty and such mail is refused like any non-client
  domain. **Address literals** (`root@[127.0.0.1]`) are refused by the same
  table: Postfix counts a literal of its own address as local whatever
  `mydestination` says (found by the matrix's open relay section).
- **The E5-01 single-file certificate mounts could not be renewed.** A
  Docker mount of one file keeps showing the old file after a renewal tool
  replaces it by rename. The TLS material is now a mounted folder
  (`CONTINGENCY_TLS_DIR`). The key and its chain are one file (`mail.pem`),
  replaced by one rename.

### 2. TLS (`matrix.md`, sections 1-2; `main-tls.md`)

- Server: offered to every client, never required. TLS 1.3 and 1.2
  negotiated; 1.1 and 1.0 refused (OpenSSL 3.5 refuses them at its default
  security level anyway). A TLS 1.0/1.1-only client fails the handshake.
  When it retries without TLS, as MTAs do, the mail is accepted. One log
  line per TLS connection: `Anonymous TLS connection established from …:
  TLSv1.3 with cipher TLS_AES_256_GCM_SHA384 …`.
- Client: `may` towards the world. Towards `main`, `CONTINGENCY_MAIN_TLS`:
  - `may`: `Untrusted TLS connection established to main…`.
  - `verify` with `main-ca.pem`: `Verified TLS connection established to
    main…`.
  - `encrypt` against a `main` without TLS: deferred, `TLS is required, but
    was not offered`.
  - `verify` against an expired certificate at `main`: deferred, `Server
    certificate not verified`.

  In both failure cases the message waits in the queue with its reason.
  After `main` is fixed, it is delivered and the queue empties.
- The mta image gains `ca-certificates` (with `openssl`, 184 → 198 MB) for
  verifying a `main` with a public certificate.

### 3. Renewal under traffic (`renewal.md`)

The certificate was replaced with `install/tls/reload-hook.sh`, during
continuous TLS traffic (30 messages over 12 s, one every half second) and with
a session held open across the reload:

- No message refused or failed; 31 of 31 (traffic plus the open session)
  delivered to `main`.
- The open session completed after the reload: a reload, not a restart.
- The served certificate changed. The hook checks this itself, by
  fingerprint, from port 25.
- Wrong key, expired, and wrong name were each refused by the hook (exit 1),
  and the old certificate stayed served.

### 4. Expiry (`renewal.md`, "Expiry")

- A short-lived certificate (4 minutes): `install/tls/check-cert.sh` gave
  WARNING before expiry (threshold 21 days) and CRITICAL after it, for both
  the installed and the served certificate.
- After expiry, opportunistic senders still deliver over TLS. A sender that
  verifies refuses it (`certificate has expired`). The hook refuses to
  reinstall the expired file.
- The E5-07 check script will run `check-cert.sh`.
- **Requested change (E4-14, status page):** a condition "the mail
  certificate expires within 21 days / has expired". The admin service
  cannot see the certificate today (only `mta` mounts the TLS folder). The
  change needs either the certificate alone mounted into `admin`, or a read
  through `docker exec` into `mta`. Not implemented; for the owner to accept
  or refuse.

### 5. Protections, matrix and open relay (`matrix.md`, `flood.md`)

- The compatibility matrix has 16 legitimate cases, **all accepted**:
  - TLS 1.3; TLS 1.2; plain text; no SNI; the plain retry of a TLS 1.0/1.1
    client.
  - Greetings with an IP literal, with an invalid name, and plain `HELO`.
  - A sender with a plus sign; a quoted local part; an empty sender.
  - 8-bit content; about 9.5 MB; 100 recipients; a sender domain with live
    DNS.
- Protections: the banner is the host name only. `MAIL` without a greeting
  gets 503. `VRFY` 502, `EXPN` 500. A non-existent sender domain gets 550,
  while a temporary DNS failure is deferred (by configuration;
  `unknown_address_tempfail_action = defer_if_permit`). Size: a declared
  20 MB is refused at `MAIL` (552), an undeclared 10.8 MB after the data
  (552). The 1001st recipient gets `452 4.5.3`.
- **Measured and changed:** a connection rate limit of 10 per second refused
  the matrix itself (11 quick sessions in one second from one client). It
  is now 60 per second.
  - A burst of 300 connections: 126 greeted, 174 refused with 421.
  - 55 held connections: 50 held, the rest refused.
  - Normal mail was accepted 2 seconds later in both cases.
- Open relay, from outside: these 11 attempts are all refused:
  - an outside domain, also with a forged client sender or an empty sender;
  - the percent hack, a bang path, a source route;
  - the internal domain and its catch-all;
  - the host name, twice;
  - an address literal.

  Mail to a client domain is accepted, by design. Other destinations get 454
  (temporary), kept from E1.
- **A sender domain with a null MX** (RFC 7505, "accepts no mail") is
  refused (`5.7.27`). Example: `example.com` now publishes one. Such a
  sender can receive no reply or bounce, so this is consistent with the
  decision; recorded.
- Test fixture: the suite's outside sender domain `sender.test` must now
  exist in DNS. The test overlay gives it to Docker's resolver through a
  network alias on an always-running container (`sender-domain`). An alias
  on `main` failed: it disappears in the "main down" scenarios.

### 6. SMTP smuggling (`matrix.md`, section 5)

Postfix 3.10.13 has the fixes for CVE-2023-51764. `smtpd_forbid_bare_newline
= normalize` and `smtpd_forbid_unauth_pipelining = yes` are the defaults,
and `main.cf` also sets them explicitly. All six published sequences were
sent, each followed by a smuggled transaction. No smuggled message reached
`main`; the carrier messages did. The count was checked to be real: the
same search finds the carriers.

### 7. Backscatter

`docs/OPERATOR-GUIDE.md` now explains the recipient policy's effect: with "any
address", mail that `main` refuses waits (`soft_bounce`) and is returned to a
possibly forged envelope sender at the end of the queue lifetime. "Listed
only" refuses it during delivery instead. The PRD (section 10, risk 4) already
describes it.

### 8. Settings changed

| Setting | Change |
|---|---|
| `CONTINGENCY_TLS_DIR` | **New, required**: the appliance's TLS folder (`mail.pem`, optional `main-ca.pem`), mounted read-only into `mta` only. The check (`preflight.sh`) requires `mail.pem`, owner-only. |
| `CONTINGENCY_TLS_CERT`, `CONTINGENCY_TLS_KEY` | No longer mounted. They name where the client's tooling keeps the files; the hook copies them into the folder. |
| `CONTINGENCY_MAIN_TLS` | **New, optional**: `may` (default), `encrypt`, `verify`. |
| `CONTINGENCY_INTERNAL_DOMAIN` | Now also given to `mta` (section 1). |

The static compose check now refuses the TLS folder in any other container,
and a writable TLS folder (2 new breaks). The audit expects the folder mount.

### 9. Not changed, for the owner

- **TLS 1.0/1.1 stay off** (recommendation). Keeping them would need
  OpenSSL security level 0 for every client. Their senders deliver in plain
  text instead.
- **`CONTINGENCY_MAIN_TLS` default `may`**; the recommendation to installers
  is `verify` when `main` supports TLS.
- **Status page certificate condition**: section 4.
- **`compatibility_level` is 0** (Postfix's backward-compatible defaults;
  the log says so at start). One consequence: `smtputf8_enable = no`. A
  sender that needs SMTPUTF8 (a non-ASCII address) cannot deliver to the
  appliance, although `main` might accept it. Enabling it needs the copy
  path (LMTP to Dovecot) tested. Proposed for E5-11 or a later epic.

### 9a. The scenario suite (`suite.txt`, `suite-rerun-08.txt`)

- Two full runs, production definition + test overlay:
  - Before the last two changes (rate limit 60, refusal table as regular
    expressions): **108 of 108, all scenarios passed**.
  - On the final configuration: **107 of 108**. One check of scenario 08
    failed: the copy for alice was deferred once (`lost connection with imap
    while receiving the initial server greeting`, the LMTP service of
    Dovecot). It was delivered at the next retry, after the check's
    30-second wait.
- Scenario 08 alone, five times on the same stack: 15 of 15.
- The LMTP hop is not changed by E5-04. The drop happened once in the run.
- **Finding for E5-07 (logs):** the cause cannot be read, because Dovecot
  writes its whole log to syslog (`log_path = syslog`, the default) and the
  imap container has no syslog. Every Dovecot log line, errors included, is
  lost; `docker logs` of imap is empty. Proposed fix: `log_path =
  /dev/stderr` in `dovecot.conf`, then the drop can be traced if it
  returns.

### 10. Acceptance status

| Criterion | Status |
|---|---|
| P4: inbound TLS from a modern client; outbound and relayed TLS where offered; renewal under traffic loses and refuses nothing; invalid replacement refused | **PASS** (sections 2, 3) |
| Compatibility matrix complete, every legitimate case accepted; protocol range recorded with its reason | PASS (16 of 16; `MAIL-TLS.md` section 2) |
| Open relay test from the outside host refuses everything it should | PASS (11 of 11 refused, client domain accepted). On the laptop the outside host shares the machine; **on a separate host: pending: test host** |
| Each step 7 protection decided with its reason; none rejects a matrix case | PASS (`MAIL-TLS.md` section 7) |
| Smuggling check | PASS (version 3.10.13; 6 sequences) |
| Warning before expiry in the check script; status page change recorded | PASS (`check-cert.sh`, for E5-07); status page: requested change |
| TLS results in the log for each connection | PASS |
| Evidence | `docs/evidence/E5-04/` |

Pending on the test host:

- Per-client limits count the sender's address. Docker Desktop shows every
  sender as the Docker gateway (172.20.0.1). A Linux host keeps the real
  address: confirm in the `mta` log (`connect from …[address]`) during E5-12.
- The open relay test from a separate machine.

The renewal and `main` TLS tests run locally only. Making them CI gates
(they assume the local project name) is for E5-14. The matrix and flood
tests run in CI.

## E5-05: Network exposure and the host firewall template

Laptop (Docker Desktop 28.3.3), 2026-12-24. Design, tables and decisions:
`docs/NETWORK.md`. Template: `install/firewall/`. Evidence:
`docs/evidence/E5-05/`. On the laptop, every connection reaches the
containers through Docker Desktop's port forwarding, so a firewall lab stands
in for the test host. The lab is a Linux host of its own (Docker in Docker,
with its own kernel firewall tables and engine), plus outside machines with
known source addresses (`prototype/tests/e5-05/lab.sh`).

### 1. Findings

- **The trap is real on this Docker version.** An INPUT rule blocking the
  webmail port for one source has no effect: the port still answers, and the
  rule counts zero packets. The same rule in DOCKER-USER blocks it.
- **A container that is only on internal networks cannot publish a port.**
  Docker silently ignores the publication. This shaped the segmentation:
  webmail and admin need a bridge of their own for their published port. The
  test overlay gives imap a test-only bridge for its test IMAP port.
- **Turning off address translation is not an outbound block.** On Docker
  Desktop the VM translates anyway, so webmail and admin still reached the
  outside. The block is a firewall rule on their bridges, which are named for
  it (`ct-web`, `ct-admin`; `ct-edge` for the mta).
- **Docker 28 drops direct routed access to container addresses** by itself.
  A stranger with a route to the container networks reached nothing, even
  without the template. A positive control proves the route works: a
  throwaway container on a network in Docker's "routed" mode answered the
  same stranger. The template's catch-all drop blocks even that control, so
  it is a real second layer.
- **The rules must load before Docker starts.** Docker keeps an existing
  DOCKER-USER chain, so the rules load first and Docker keeps them. Without
  the boot unit, a reboot exposes webmail and admin again.

### 2. Segmentation (`reach.txt`)

The single network is replaced by five:

| Network | Members | Kind |
|---|---|---|
| edge | mta | the only route out |
| mailbox | mta, imap, webmail | internal |
| signing | mta, dkim | internal |
| web | webmail | published port only |
| admin | admin | published port only |

From each container, the result is:

- admin reaches no other container;
- dkim reaches only the mta;
- webmail does not reach dkim or admin;
- imap and dkim have no route out.

One residue remains: imap can open the webmail's port 80, because both are on
`mailbox`. Separating them would need one more network for a minor gain.

### 3. Scans and the template (`lab/`)

| Check | Result |
|---|---|
| Full TCP scan, management network | 22, 25, 8080 only |
| Full TCP scan, terminator | 25, 8081 only |
| Full TCP scan, stranger | 25 only |
| UDP (top 50) | nothing answers |
| Internal ports at the host's external address (24, 143, 12345, 587, 8892, 2375, 2376) | closed |
| Docker API on the network | none (socket file only) |
| IPv6 | nothing answers |
| Reboot with the rules loaded first | all scans pass |

Each rule was removed in turn:

- **Detected** for every rule whose effect a probe can see: mail, terminator
  and management allows, SSH allow, the host's final drop, the mta's port 25
  and DNS allows, and the final outbound drop. The webmail and admin drops are
  detected when the catch-all is off.
- **Not visible** for the backstops: the catch-all (Docker already drops
  routed access), the webmail and admin outbound drops (no address
  translation, plus the final drop), the invalid-packet drop, and host
  housekeeping rules (loopback, ping, replies, host DNS).

### 4. Outbound

The suite passed 108/108 with the template's outbound rules loaded in Docker
Desktop's VM, while the connection tracker recorded all 19,223 new
connections. Every container connection went to another appliance container
or to a test service (main, the test DNS). There were none to the outside:
no update check, no revocation lookup, no time synchronization. Nothing hung.
Unexpected attempts: none.

In the lab, the mta reaches only TCP 25 and the resolver; webmail, admin,
imap and dkim reach nothing outside.

Limit: name lookups go to Docker's resolver inside each container, so the
host-side watch does not show them.

### 5. Decisions

| Decision | Choice | Reason |
|---|---|---|
| Firewall tool | iptables (DOCKER-USER), with notes for ufw, firewalld and network firewalls | DOCKER-USER is an iptables chain; ufw and firewalld write INPUT, which the trap bypasses |
| IPv6 | IPv4 only; the readiness check refuses an IPv6 bind address | the template has no IPv6 rules; an IPv6 publication would bypass them |
| Segmentation | five networks, implemented | cheap, and the suite passes unchanged |
| Bridge names | fixed (`ct-edge`, `ct-web`, `ct-admin`) | the firewall must name them; consequence: one appliance per host |

### 6. Settings and checks changed

- `compose.release.yaml`: the networks.
- `compose.test-overlay.yaml`: test services on `edge`; imap's test bridge;
  config-init without a network.
- `install/lib/validate.sh`: IPv6 bind refused.
- `check_compose.py`: networks, internal flags, address translation, bridge
  names (5 new breaks).
- `audit-hardening.sh`: networks per container and internal networks
  (93 checks; new break detected).
- `test-validate.sh`: 25 cases.

### 7. Acceptance status

| Criterion | Status |
|---|---|
| P5: the outside scan shows exactly the intended ports and sources; internal ports unreachable from other machines and from the host's external address | **PASS** in the lab; from a separate physical machine: pending: test host |
| The trap reproduced and recorded; the template blocks port 80 from an unauthorized source despite publishing | PASS (`lab/trap.txt`, `lab/template.txt`) |
| The test script passes against the template and fails when a rule is removed | PASS for every rule with a visible effect; the backstops are listed (`lab/breaks.txt`) |
| Unexpected outbound attempts | none (`watch/report.txt`) |
| The outbound-restricted run passes the suite | PASS (108/108) |
| IPv6 decision recorded and tested | PASS (IPv4 only; `lab/ipv6.txt`) |
| Evidence | `docs/evidence/E5-05/` |

Pending on the test host:

- a reboot with systemd;
- the scan from a separate machine;
- ufw or firewalld next to the template.

Not yet in CI: the lab needs a privileged container and takes about 30
minutes. Making it a CI gate is for E5-14.

## E5-06: Persistence, backup, restore and disk-full behavior

Laptop (Docker Desktop 28.3.3), 2026-12-26 to 2026-12-28. Scripts:
`install/backup.sh`, `install/restore.sh`, `install/check-space.sh`.
Procedures: `docs/RUNBOOKS.md` (1 to 5), `docs/OPERATOR-GUIDE.md` section 12;
key protection: `docs/SECURITY.md`. Tests: `prototype/tests/e5-06/`. Evidence:
`docs/evidence/E5-06/`. The "clean host" is a Docker-in-Docker host of its own
(own engine, own volumes, images loaded from files as a release pull would),
standing in for the second machine (pending: test host).

### 1. Findings

- **F1 (fixed): admin could act on the wrong container.** It picked a
  container by the Compose service label only: any project, stopped or
  one-off containers included. Helper containers made from the appliance's
  images inherit those labels, so an apply during a backup could stop or exec
  in a helper (`DaemonRefused`, reproduced 6 times in 6). admin now requires
  the project label, `oneoff=False`, and prefers a running container; the
  scripts also blank the labels on their helpers. The race test passes 6/6.
- **F2: mail for a domain the state does not know goes straight to the
  internet** (`default_transport = smtp`, no relay host). A queue restored onto
  a different state therefore sends its messages elsewhere: shown with
  `--allow-state-mismatch` (1000 messages tried `sender.test`, not `main`).
  `restore.sh` refuses a queue whose configuration is not the one it was
  backed up with.
- **F3: the admin UI cannot replace a DKIM key.** It creates a key only when
  none exists; replacing a key after a lost backup means deleting the key
  folder first (`docs/SECURITY.md` section 2).
- **F4: the domain limit is reported as an invalid name** ("This domain name
  is not valid: invalid state: too many domains configured (limit 20)").
- **F5: out of inodes, Postfix does not refuse.** Its free-space check counts
  bytes only; with no inode left, cleanup retries the queue file and the
  client waits until it times out. Nothing is lost (the sender keeps an
  unaccepted message and retries), but it is slower to notice than a 452.
  `check-space.sh` reports inodes; there is no Postfix setting for it.
- **F6 (fixed): failures before any change were reported as "rollback
  failed".** A full config volume failed the apply at staging, with nothing
  live changed, but the result asked for a repair. admin now reports these
  failures (staging, pre-check, snapshot) as "Failed before any change", and
  removes the staging folder and any key the run created. A unit test that
  was meant to reach a rollback stopped at the pre-check because of this; it
  now reaches the reload.
- **F7 (fixed): the Status page could show a drift that was not there.** The
  periodic drift check (every 5 minutes) did not take the apply lock. One that
  ran between an apply's swap and its commit compared the new files with the
  old state, and the page showed "The live configuration differs from the
  saved state" until the next check; "Check now" found nothing. Seen once,
  during the full-config test. A check now drops its result when the
  journal shows an apply in progress at its start or was written while it
  ran; the last report is kept ("Check now" says a change is being
  applied). A first version held the apply lock instead: the pages refuse a
  change while that lock is held, so a save made during a check was
  refused, and scenario 79 caught it.

### 2. Backup and restore decisions

| Part | Volume | How it is copied | Why |
|---|---|---|---|
| config | `_config` | online, when the journal's last line is `end` or `reconciled`; rechecked after the copy (3 tries) | applies are rare and journaled; no stop needed |
| keys | `_dkim-keys` | online, same rule | written only by an apply |
| mail | `_mail` | imap and webmail stopped | Maildir plus Dovecot indexes |
| webmail | `_webmail-db` | with mail | sqlite |
| queue | `_queue` | mta stopped (limit 300 s) | the Postfix queue has no safe online copy |

- Encryption: gpg, symmetric AES-256, passphrase file. The keys part is
  refused unencrypted unless `--allow-unencrypted-keys`.
- Checksums: one SHA-256 list per part, built inside the archive stream after
  the services are back (the stop windows went from 66 s and 17 s to 14 s and
  5 s); `SHA256SUMS` covers the manifest, archives and lists.
- The services stopped are restarted by a trap, also on failure (shown by
  failing the mail and queue copies on purpose).
- `restore.sh` checks the format, the passphrase, every checksum, the
  release (newer always refused, older only with the option), the target (a
  host with data needs `--target same --replace`; safety copies first), and
  the queue (refused onto a non-empty queue, or without its configuration).
- After a backup, `postqueue -f` retries at once the copies that waited while
  imap was stopped (they otherwise wait for Postfix's next retry).

### 3. Restore drill (P6)

Large state on the source: 20 domains, 1000 mailboxes, 3000 stored messages
of about 20 KB, 1000 queued with `main` down (mail volume 109 MB, queue
28 MB, 14728 and 2108 inodes).

| Stage | Time |
|---|---|
| Backup (all parts, encrypted, 97 MB) | 92–100 s; mail/webmail stopped 14 s, mta 5 s |
| Clean host: release images loaded | 53 s |
| Restore: verification | about 45 s |
| Restore: extraction | 12–16 s |
| Restore: all services healthy | 14–17 s |
| Restore total, to reconcile "nothing to fix" | 94 s |

Against the target of 1 hour: **PASS**. Repeated with the final scripts and
admin on 2026-12-28 (`restore-final.txt`): 206 s, the laptop being about ten
times slower that day (the admin's hash timing test showed the same factor);
reconcile "nothing to fix". Checks (`checks.txt`): the 40 key
files byte-identical; 20 domains and 1000 mailboxes; passwords work and a
wrong one is refused; 3000 stored, none corrupt; the 1000 queued messages at
`main` exactly once (1000 distinct, 0 duplicates, 0 missing); DKIM PASS
against the unchanged DNS records for client.test and big01.test. Scenario
suite against the restored appliance: 28 of 29 (scenario 71 adds a domain;
the large state is at the 20-domain limit, F4).

Refusals and partial restores (`cases.txt`), all as intended: unencrypted
keys; failed copies leave every service running; older release refused and
allowed with the option; newer release refused even with it; damaged
archive; wrong passphrase; clean target on a used host; same host without
`--replace`; queue onto a non-empty queue; queue onto another state.
config+keys alone on a clean host: 21 s, working appliance with empty
mailboxes. Older config onto newer mail: the orphaned mailbox folder is
kept and shown on the Status page.

Loop under traffic (`loop.txt`, one message every 2 s to port 25, 20
cycles): **20 of 20 PASS**. Each cycle: backup about 100 s (mail/webmail
stopped 13–14 s, mta 4–5 s), restore 85–103 s, keys byte-identical, no
corrupted index, no duplicate at `main`, nothing lost. 1890 messages sent,
1847 accepted, 43 refused while mta was stopped for the queue copy (a
connection refused: the sender keeps the message and retries). In 17 cycles
the backup's queue held 1 or 2 messages that had already reached `main` and
waited only for their copy (they arrived while imap was stopped); after the
restore each added its copy, so the stored count is 1–2 above the backup's
mail part. A first run counted before the queue was delivered and flagged 7
cycles for this reason (`loop-run1.txt`); the check was corrected, and
`backup.sh` now retries the queue right after the mail copy.

### 4. Disk full (P7)

Each volume on an ext4 file system of its own (loop devices on the clean
host: queue 256 MB, mail 64, config 32, keys 16; queue with 2048 inodes for
the inode case). The approach to full, full, and the recovery. One inode run
(`full-inodes-run2-noloop.txt`) ran after the clean host's loop devices were
used up: the small queue volume was not created and the fill wrote 516030
empty files to the ordinary volume, on the whole Docker disk, before it was
stopped and the files deleted. The test now releases its loop devices and
refuses to fill anything but a small test file system.

| Volume | Approach | Full | Recovery | Lost |
|---|---|---|---|---|
| queue (space) | check-space WARN at 16%, CRIT at 8%; mail accepted | `452 4.3.1 Insufficient system storage` at MAIL once free < 1.5 × message size limit (at 9 MB free) | 24 of 24 queued delivered; new mail accepted | none |
| queue (inodes) | CRIT at 0% inodes | connections wait until the client times out (F5) | queue empty, every accepted message at `main` once | none |
| mail | CRIT | the original reaches `main`; the copy is deferred (`451 4.2.0` from imap) | the copy stored (25 → 26) | none |
| config | CRIT | the change fails with nothing changed: refused when the journal cannot be written (volume at 0 bytes), or failed at staging when a few blocks remain (F6); the state files unchanged; mail accepted | the same change applies and verifies | none |
| keys | CRIT | the domain creation fails, rolled back, no key folder left | the same change applies and verifies | none |
| host disk | not tested (one shared disk on the laptop) | container logs capped at 10 MB (E5-02) | | |

**A full mail volume and the original message:** the copy is not a separate
message. It is an extra recipient (`recipient_bcc_maps`) in the same queue
file; the original recipient is delivered and marked done, and the queue file
stays with only the copy recipient until imap accepts it. The original is
never rejected or delayed (P7 confirmed).

`queue_minfree` is not set: Postfix's own check (1.5 × the message size
limit) already refuses before the disk is full, and no setting covers inodes.

### 5. Acceptance status

| Criterion | Status |
|---|---|
| P6: restore drill on a clean host, within target, keys byte-identical, DKIM verifies, queue exactly once, mailboxes, passwords, mail | **PASS** on the Docker-in-Docker clean host (94 s); on a second machine: pending: test host |
| 20 backup and restore cycles under traffic | **PASS** (20 of 20) |
| Dry runs, checksums, refusals, mta always restarted | **PASS** (`cases.txt`) |
| Unencrypted-keys refusal | **PASS** |
| P7: safe behavior per volume, nothing lost, no manual repair; full mail volume documented | **PASS** (table above); the status page shows no disk condition (owner decision, below) |
| Free-space and inode guards: WARN and CRIT at the thresholds | **PASS** for `check-space.sh` |
| Key protection guidance | **PASS** (`docs/SECURITY.md`) |
| Full scenario suite on the release stack (admin changed) | all pass but 79 with the first F7 fix; with the final admin the admin scenarios (70–93) pass (`suite-release.txt`) |
| Evidence | `docs/evidence/E5-06/` |

Open for the owner: a disk condition on the Status page (a change to E4-14,
not made here); `check-space.sh` is the guard until then, and E5-07's check
script will call it.
(E5-07: the check script applies the same thresholds itself, in one helper
container, instead of calling it.)

## E5-07: Host requirements, sizing and the monitoring check script

Laptop (Docker Desktop 28.3.3), 2026-12-29. Results: `docs/SIZING.md`;
the check script `install/check.sh` (operator guide section 16, runbooks
section 6). Tests: `prototype/tests/e5-07/`. Evidence: `docs/evidence/E5-07/`.
Sizing, versions and the daemon restart ran on Docker-in-Docker clean hosts
holding the E5-06 large state (20 domains, 1000 mailboxes).

Owner decisions (2026-12-29): supported hosts Ubuntu 24.04 and Debian 12,
Docker Engine 26+, Compose v2.24+; the load profile of the ticket run for 15
minutes per case instead of an hour; queue age thresholds 1 hour (warning)
and 24 hours (critical), raised only while `main` accepts connections; the
admin conditions read from its files, with no change to admin.

### 1. Findings

- **F1: the copies grow without end.** Every message received is kept as a
  copy in the `mail` volume, with `main` up or down, and nothing removes
  them. At the profile: about 6 GB a day, 2.3 TB a year. The queue is
  bounded (100 days, and only during outages); the mail volume is not.
  Change request below.
- **F2: a clock a few minutes fast breaks signatures.** OpenDKIM refuses a
  signature dated more than about 5 minutes ahead (dkimpy accepts up to 10
  hours): at +10 minutes the appliance's mail fails DKIM at receivers using
  OpenDKIM. A clock behind makes a renewed certificate "not yet valid". A
  jump past 100 days would expire the whole queue (from the documentation;
  pending: test host). Time synchronization is required (SIZING section 5).
- **F3 (fixed): Dovecot's log was lost** (the E5-04 finding). `log_path =
  /dev/stderr` in `dovecot.conf`; `docker logs imap` now shows Dovecot's
  lines. They include the user name of logins (as Postfix's include
  addresses); the logs stay on the host, capped.
- **F4 (fixed): the open-file limit was left to the host.** 1,048,576 on the
  engines tested, but hosts can give containers 1024. The release definition
  sets 65,536 for `mta` and `imap`; the compose test refuses a definition
  without it. The behavior above 1000 simultaneous connections with the low
  limit was not tested.
- **F5: one heavy sender gets temporary refusals.** Above 60 connections a
  minute from one address (E5-04) Postfix answers 421; the first load tool,
  one connection per message, was refused 80 times in 200 at the peak rate.
  Senders retry; large senders reuse connections. Recorded in SIZING
  section 8; no change.
- **F6: the runtime's event history cannot count crashes.** It keeps the
  last 256 events, about one minute on a host with health checks. The check
  script reads the restart count instead (raised only by the restart
  policy, so an operator's stop and start is not counted); it counts since
  the container was created.
- **F7: drift is known to the script only from admin's log.** The periodic
  drift check keeps its result in memory; the script looks for its log line
  in the last 11 minutes. A restart of admin, or a log rotation, hides it
  until the next check finds it again. A machine-readable status (change
  request) would remove this gap.

### 2. Sizing (`docs/SIZING.md`)

- Load profile, 995 messages in 15 minutes each case, all accepted: the
  appliance under 0.1 processor on average, peak 0.66 of one (`imap`);
  memory peak 125 MB (`mta`, 995 queued), all five under 300 MB. The E5-02
  limits are kept, with margins of 4 to 19 times (table in SIZING section 2).
- Disk per message: `mail` S + 4 KB per copy, `queue` 1.02 S + 8 KB, 2 queue
  files; the formulas predict the runs within 1 %.
- After a 15-minute outage the 995 queued messages reached `main` in 29 s.
- Cold start, 2 processors 2 GB and 4 processors 4 GB: 16–17 s (target 5
  minutes).
- Versions: Engine 26.0.2 with Compose 2.24.0, and Engine 28.3.3 with Compose
  2.39.2 (E5-06): restore of the large state and every check passed. The
  drill's two sends after the restore were 1 s apart on the faster engine
  and hit the submission rate limit (1 a second, E1-08): the drill now
  waits 2 s between them.
- Daemon restart: live restore off, every service healthy 8 s after the
  daemon was back; on, nothing restarted but port 25 did not answer the host
  meanwhile. Decision: Docker's default (off).

### 3. The check script

`install/check.sh`: read only; one line or `--detail`; exit 0, 1, 2, 3;
about 8 s on the laptop, 3.6 s on the clean host (target 10 s); at most 4 s more when `main` does not answer. It checks
the five services (running, healthy, restarted after a crash, crash loop),
port 25 and STARTTLS from the host, the certificate (21 and 7 days, the one
served against the installed one), the admin and webmail routes, the queue
(count, oldest; alarms only while `main` answers), `main` reachable or not
(in the text), space and inodes of every volume and of the container
storage (20 % and 10 %), missing signing keys, an unfinished apply, a failed
rollback, drift, the host clock, and the age of the newest backup when a
folder is given. Never prints an address or a secret.

Conditions produced for real (`cases.txt`): **36 of 36**. Each service
stopped in turn (critical, named) and back (OK); admin's state file made
invalid (critical: unhealthy); certificates 10 days, 5 days from expiry and
expired (warning, critical, critical); **`main` down with mail queued: OK,
"main unreachable; queue 3"**, also past the age thresholds (no false
alarm); `main` back with the queue held (warning, then critical, then OK);
a key folder removed (warning); an unfinished apply and a failed rollback in
the journal (warning, critical); space thresholds (warning, critical); the
clock unsynchronized, synchronized, not checkable (warning, OK, OK); backups
missing, 28 days old, new, not configured (warning, warning, OK, OK); right
after `backup.sh` (OK: its stops are not crashes); drift (warning); mta's
master ended from inside once, three times, and a minute later (warning,
critical, warning).

Simulated, because the laptop cannot produce them for real: the clock state
(a stand-in `timedatectl`; Docker Desktop's clock is shared by every
container and was not touched), the journal lines (appended to the test
journal, then restored), and the space thresholds (raised above the laptop
disk's free share; the real full volumes are E5-06's tests). Real tests:
pending: test host.

The first run had 31 of 34; the failures were in the test or the text. A
stopped `main`, whose name then does not resolve, made the check take 16 s:
the probe of `main` is now cut off at 4 s and counts as unreachable (10 s on
the laptop with `main` down, `cases-outage-final.txt`).

### 4. Change requests for the owner

- **Copy retention (F1):** an optional limit on the age of copies in the
  `mail` volume (for example, delete copies older than N days, set by the
  client), or a documented manual procedure. Without it the volume needs
  sizing for years.
- **A machine-readable status (F7):** a local, read-only status route or
  file written by admin (inconsistent, drift, missing keys, last apply), so
  the script does not read admin's files and log.
- **The Status page:** the check script's conditions that the page does not
  show (disk space, certificate expiry, backup age, clock) could be shown
  there as well (with the E5-06 request for a disk condition).

### 5. Acceptance status

| Criterion | Status |
|---|---|
| `docs/SIZING.md`: supported combinations, each tested; measured numbers; formulas within a stated tolerance | **PASS** for the engine and Compose versions (oldest and newest); operating systems: pending: test host; formulas within 1 % |
| Wrong clock documented with evidence; detected by the install check and the monitoring script | **PASS** for the evidence (`clock.txt`) and the script (`cases.txt`); the install check is E5-08 |
| Resource limits from the measurements; whole suite passes | Limits kept with recorded margins; open-file limit added; suite: **PASS**, all 38 scenarios, 108 checks (`suite-release.txt`) |
| Cold start on minimum and recommended host | **PASS** (16–17 s, target 5 minutes) |
| `check.sh` read only, right code and message for each condition, no false alarm during an outage | **PASS** (36 of 36; clock, journal and space simulated, real: pending: test host) |
| Runtime under 10 s | **PASS** healthy (8 s on the laptop, 3.6 s on the clean host); 10 s on the laptop with `main` unreachable by name |
| Evidence | `docs/evidence/E5-07/` |

## E5-08: Installer kit: readiness check, guided install, verification

Laptop (Docker Desktop 28.3.3), 2026-12-29. Scripts: `install/preflight.sh`
(the host checks added to the E5-01 settings check), `install/install.sh`,
`install/verify-install.sh`, shared helpers in `install/lib/common.sh`.
Harness: `prototype/tests/e5-08/` (new Docker-in-Docker hosts). Evidence:
`docs/evidence/E5-08/`.

### 1. Findings

- **F1 (fixed): admin wrote the DKIM private keys with blank lines** (after
  the PEM header and before the footer). OpenDKIM accepts them, so signing
  worked; OpenSSL 3 refuses them, so any tool reading a key failed (the
  key check of `verify-install.sh` did). New keys are standard PEM (unit
  test). Keys written earlier keep working; `verify-install.sh` skips the
  blank line when it reads them.
- **F2 (fixed): a missing docker program was not detected.** The scripts'
  `docker` wrapper function (for the laptop's shell) made `command -v
  docker` succeed: preflight said "the daemon does not answer" (still a
  FAIL, with the wrong advice) and `check.sh` would not report UNKNOWN. Both
  now look for the program.
- **F3: image IDs depend on the image store.** The same image has one ID in
  Docker Desktop's containerd store and another on a Linux engine's
  overlay2 (measured). `images.lock` therefore lists a content fingerprint
  (the layer digests and the start settings, `install/lib/common.sh`), equal
  in both. E5-09 may replace it with the registry's signed digests.
- **F4: an image pinned by its registry digest cannot come from a plain
  `docker load`** on an overlay2 engine: the load does not restore the digest
  reference, so the webmail image (pinned by digest) is pulled even with a
  bundle. The offline bundle (E5-09) must solve it (for example a local
  registry, or loading into the containerd store).
- **F5 (fixed): the certificate needed a manual step before the first
  start** (`reload-hook.sh` into the TLS folder). `install.sh` does it (step
  4); before an installation, the readiness check reports the missing folder
  as a warning instead of a failure.
- **F6: with an initial password, admin starts with default settings**, so
  the address of `main` is empty until it is set on the Settings page (mail
  waits in the queue). `install.sh`'s next steps and the operator guide say
  so. Change request below.
- **F7: outgoing port 25 is blocked on the laptop's network**: the readiness
  check warns, as it will at many providers.
- The settings checks pass 25 of 25 on Linux as an ordinary user; on the
  laptop's Git Bash 20 of 25, before and after this ticket (file modes and
  the port table are not Linux's there).
- The admin hash timing unit test (1000 hashes under 60 s, debug build) failed
  on the slow laptop, as in E5-06; unchanged code.

### 2. Decisions

- **Order:** readiness, volumes, initial password, certificate, images,
  start, next steps (the ticket's order, with the certificate added).
- **Initial password:** generated by default (20 characters from an
  unambiguous alphabet), written owner-only for the admin user (uid 9999),
  shown once at the end (to the terminal when there is one), then the file
  is deleted once admin has stored it hashed. A marker file tells an
  interrupted run's password from one the installer provided, so a later
  run shows it instead of losing it. `--no-password` keeps the setup code.
  Generating needs root; the other steps need the docker group and access
  to the certificate, its key and the TLS folder.
- **Idempotence:** an existing volume, certificate, password or settings file
  is never touched; `up -d` recreates nothing that is up to date; no step
  removes anything.
- **Volumes:** created with the labels Compose expects; the first container
  that mounts an empty volume copies the image's files and owners in.
- **verify-install.sh** reuses the hardening audit (ports by listing), the
  certificate check and the monitoring check; the smoke test runs only when
  asked, with a mailbox the installer created; the password is passed to
  curl from a file, never on a command line.

### 3. The harness (`cases.md`): 53 of 54, and the one failure fixed

| Group | Cases | Result |
|---|---|---|
| Preflight: each check's failing condition (clock off, synchronized, not checkable; supported and other OS; no docker; port in use; wrong group number; expired certificate; certificate without chain; another name; key of another certificate; bind address not on the host; unpinned tag; a password in the settings file; main unreachable; outgoing 25 blocked; DNS; a corrupted bundle; a tag missing from the registry; no registry check) | 22 | 21 PASS; "no docker" had the right FAIL with the wrong message (F2), fixed and re-tested (`pf-no-docker-fixed.txt`) |
| Refused installs: port in use, wrong group, expired certificate: nothing created | 5 | PASS |
| Dry run: nothing created | 2 | PASS |
| Clean install (155 s, bundle load and webmail pull included); password works; its file deleted | 4 | PASS |
| Re-run: no container, volume or file changed; no password shown; installation detected; a second project refused | 5 | PASS |
| verify: clean (13 s), with a domain, the report, the smoke test (port 25 to the mailbox, webmail login and send), a stopped service, a missing key, a wrong certificate, an extra published port, an unhealthy service, restored | 10 | PASS |
| Interrupted install: SIGKILL while loading images, then while waiting for the services; the third run finishes and shows the first run's password, which works; main unreachable only a warning; verify passes | 8 | PASS |

Simulated, the laptop cannot produce them: the clock state (a stand-in
`timedatectl`), the supported OS (a stand-in os-release file). Not produced:
too little memory or disk, an engine older than 26. Pending: test host
(Ubuntu 24.04, Debian 12, a real clock service, a provider's port 25).

### 4. Change requests for the owner

- **The address of main at install time (F6):** a setting in the settings
  file (or an `install.sh` option) that seeds the admin's main address with
  the initial password, so a password install relays from the start.

### 5. Acceptance status

| Criterion | Status |
|---|---|
| P8 (part): preflight, install, verify produce a working appliance on a clean host with no manual step but the settings file, the certificate and the browser | **PASS** on the Docker-in-Docker clean host (Alpine, not a supported OS); on Ubuntu 24.04 and Debian 12: pending: test host. With a generated password the browser step is the login and the main address (F6) |
| Each preflight check fails for its condition; UNKNOWN never PASS | **PASS** (a check that cannot run counts as a warning: `pf-clock-unknown`) |
| install.sh twice: unchanged; interrupted install continues; no data removed | **PASS** |
| verify-install.sh passes, and fails clearly for a stopped container, a missing key, a wrong certificate, an unexpected port, an unhealthy service | **PASS** |
| Linter, usage blocks, no secrets but the generated password, dry run where it changes anything | **PASS** (shellcheck; `--help` prints each block; install.sh `--dry-run`; preflight and verify change nothing) |
| The harness exists, results here | **PASS**; offline install: E5-09; CI: E5-14 |
| Full scenario suite (admin changed) | **PASS**: 37 of 38 scenarios in the run; scenario 21 hit the submission rate limit (two sends in one second, as the E5-07 drill did) and passes with a 2 s pause before its second send (`suite-release.txt`) |

## E5-09: Release process, offline bundle, upgrade and rollback

Laptop (Docker Desktop 28.3.3), 2026-12-30. Release: `release/` (making a
release, its test stage, the notes template, `UPGRADE-FROM`) and
`.github/workflows/release.yml`; the offline bundle: `install/bundle/`;
`install/upgrade.sh`, `install/rollback.sh`; the state migration:
`admin/src/state/migrate.rs`. Documents: `docs/RELEASE.md`,
`docs/UPGRADE.md`. Harness: `prototype/tests/e5-09/`. Evidence:
`docs/evidence/E5-09/`.

The pipeline was played on the laptop: a Docker-in-Docker **build host**
(standing in for the CI runner, with a local registry standing in for
ghcr.io) published six test releases with `release/make-release.sh`, exactly
as the workflow calls it; a Docker-in-Docker **test host** started with
`--network none` (no registry, no internet) installed, upgraded and rolled
them back:

| Release | What it is |
|---|---|
| 0.1.0 | the current images (state schema 1), webmail 1.7.6 |
| 0.2.0 | every image changed; admin built with the **test migration** (schema 2: an optional `site_note`); upgrade from 0.1.0 |
| 0.3.0 | 0.2.0 with only the webmail changed (1.7.7, the repository's pin): a single-component release; upgrade from 0.2.0 only |
| 0.2.90 / 0.2.91 / 0.2.92 | 0.2.0 broken on purpose: an mta whose health check fails / a migration that fails / an extra published port (verification fails) |

### 1. Findings

- **F1: a saved image loses its registry digest** (E5-08 F4), so a bundle of
  `docker save` archives cannot start a release pinned by digest. **The
  bundle carries a registry instead:** the registry image (pinned, checked by
  fingerprint) and its storage, holding each image by digest. `load-bundle.sh`
  serves it on 127.0.0.1:47500 and pulls each image **by digest**, so the
  engine itself checks every digest, and adds
  `CONTINGENCY_IMAGE_MIRROR=127.0.0.1:47500` to the settings (the release
  compose reads `${CONTINGENCY_IMAGE_MIRROR:-<registry>}/<image>@sha256:…`).
  It works the same on overlay2 and containerd stores.
- **F2 (fixed): `docker ps --format {{.Image}}` shortens a digest reference
  to the bare name** (which means `:latest`). The scripts that took their
  helper image from it failed offline (verify's key check said UNKNOWN). Every
  lookup now reads `docker inspect -f {{.Config.Image}}`.
- **F3 (fixed): a full rollback was refused by `restore.sh`**: after an
  upgrade the queue holds new messages (here, the copies to `main` waiting),
  and restore refuses to overwrite a non-empty queue. Restoring the backup's
  queue over them would lose the new ones and send old ones to `main` twice.
  **Decision:** a rollback **keeps the queue** when both releases have the
  same Postfix (the manifests say so); when Postfix differs it is refused
  unless `--replace-queue` (then restore's new `--replace-queued`, with a
  warning about duplicates in `main`). The test of the refusal uses a copy of
  the 0.1.0 kit whose manifest names another Postfix; the `--replace-queue`
  path itself was not exercised (no test release has another Postfix).
- **F4: on the laptop, Dovecot defers a delivery about every 30 s**: Docker
  Desktop's VM clock steps back (up to 1.1 s), Dovecot logs "Time moved
  backwards" and pauses new processes, and the LMTP connection of that moment
  is dropped (`4.4.2 lost connection … while receiving the initial server
  greeting`). Postfix keeps the message and retries it: **nothing is lost**
  (checked on a kept host: a queue flush delivered the "missing" message,
  once). The harness flushes the queue before counting. On a host whose
  clock is slewed (chrony, `timedatectl`, E5-07) the clock does not step
  back; pending: test host.
- **F5 (fixed): an upgrade whose new mta is unhealthy failed with "the
  services do not start"** without naming one: `up -d` itself fails on the
  dependency. The failure now names them (`not healthy: mta (unhealthy),
  webmail (created)`), in `upgrade.sh` and `rollback.sh`.
- **F6 (fixed): `up --wait` with the test profile always failed** ("container
  dns has no healthcheck configured", Compose 2.39): the overlay's `dns` and
  `verify` had `healthcheck: disable: true`, which `--wait` treats as a
  service with a check and no status. They have real checks now (dns answers
  a DKIM record; verify's resolver points at dns). Earlier runs ignored the
  exit code; the release test stage (`release/release-test.sh`, `set -e`)
  could not have passed. Its teardown before the audit also left `dns` and
  `verify` running (`down` without `--profile test`), and the audit failed
  on them ("extra containers"), as it should: fixed. The audit's own test
  (`install/tests/test-audit.sh`) could not build its "unpinned tag" break
  from an image pinned by digest (`name@sha256:latest`): fixed.
- **F7: the bundle is 417 MB** (418 MB with webmail 1.7.7), five images. Not
  split: it fits any USB key and any transfer that carries the `.sha256` file
  beside it; `docs/RELEASE.md` describes the transfer.
- **F8: Dovecot's LMTP logs an error on every connection** ("Can't load SSL
  certificate … The certificate is empty"): LMTP does not use TLS (internal
  network), the error is noise for monitoring. Not changed here; for E5-10
  (logs).
- **F9: the release's scan works and reports, it does not block**
  (`sbom-0.1.0/`): `make-release.sh --sbom` on the build host wrote the
  bill of materials and the scan of each of the five images and listed them
  in `SHA256SUMS`. The test release reuses the laptop's images built from
  the layer cache, so they show fixable findings (admin 24, imap 6, mta 6,
  high or critical with a fix; webmail 1.7.6: 77), as E5-03 found for cached
  builds; a release from CI uses its fresh builds. Whether a finding blocks
  a release stays the owner's decision (E5-03, `SCAN_BLOCKING`).
- **F11: release 0.1.0's scan (CI's fresh builds)**: our four images have
  no high or critical finding with a fix; the upstream webmail image (1.7.7)
  has 98. Proposal for the owner (as in E5-03): move the webmail pin to the
  newest upstream image at each release.
- **F10 (fixed): the image pipeline had never passed on GitHub**: every run
  since E4 stopped at its first step (the Rust checks ran at the
  repository's root, which has no `Cargo.toml`), so no image was ever
  published from CI and no release could be made. Fixed on the way to the
  first tag: the job runs in `admin/`; two tests against a real Docker now
  skip when the stack is not running (a CI runner has Docker but no stack);
  a failing test becomes an annotation (readable without the log); the
  dependency check runs for the first time: `admin/deny.toml` (permissive
  licenses only, every advisory fails) and cargo-deny 0.22.3 as a released
  binary pinned by checksum. It found four advisories: serde_json (three,
  fixed by 1.0.158) and ctutils (non-constant-time comparisons, used by the
  password hashes; fixed from 0.4.4, which needs Rust 1.87). **Owner
  decision: the Rust toolchain is raised from 1.85 to 1.88.0** (CI, the admin
  images, `rust-version`); the new lints fixed (format arguments, two
  idioms, no behaviour change); 285 + 61 + 61 unit tests pass. Also the
  CI audit step stopped the test services without `--profile test` (as
  `release-test.sh`, F6). The first green run: every job, images published.
- The upgrade keeps the old release's images on the host (listed in its
  report) and never removes a volume (`minor-volumes-never-removed`: the 5
  volumes through every upgrade and rollback).

### 2. Decisions

- **Version scheme:** `MAJOR.MINOR.PATCH` (`docs/RELEASE.md`); the tag
  `vX.Y.Z`; `upgrade_from_min` in the manifest (from `release/UPGRADE-FROM`)
  is the oldest release an upgrade starts from: a skip below it is refused
  with the release to install first.
- **The state schema version is the version of the whole state**
  (`settings.toml` `schema_version`). Admin migrates at start, **after** its
  safety copy (`/data/config/migration-safety/schema-<old>-<time>/`, written,
  synced and read back first), validates the result, then writes it; it
  refuses a newer version (exit 1, nothing changed). Production has no
  migration step yet; the test build (`--features test-migration`) has one.
- **Upgrade = backup check + images + orderly stop + admin first + all +
  verify.** It refuses without a complete backup of the running release
  younger than 60 minutes (`--take-backup` takes one; `--i-have-no-backup`
  overrides with a warning), refuses an unsupported jump, and stops before
  anything changes when the dry run is asked.
- **Rollback runs from the old release's kit** with the backup taken before
  the upgrade. Default: config, keys, mail and webmail restored, the queue
  kept (F3); `--keep-mail` (same Postfix and Dovecot) keeps the mailboxes
  too, so nothing received on the new release is lost.
- **Signing is off**, with a hook (`RELEASE_SIGNING` names
  `release/sign-<method>.sh`): the method is the owner's decision.
- The release workflow never builds: it checks that the tagged commit has a
  successful image run and that the four images exist, runs the test stage
  on exactly those digests (`release-test.sh`: the full suite, the port 25
  tests, the audit), then publishes the kit, the bundle, the manifest, the
  bills of materials and scan (E5-03) and `SHA256SUMS`.

### 3. The harness (`cases.md`): 62 of 62

| Group | Cases | Result |
|---|---|---|
| Bundle loader: check only; damaged (checksum), damaged inside, truncated, an image of another digest (refused, nothing loaded) | 6 | PASS |
| Offline install on the `--network none` host: no route; preflight READY; install (57 s); the mirror line added; images by digest; verify; verify after the first-run setup (a domain, two mailboxes); mail | 8 | PASS |
| Upgrade refusals: skip level (names 0.2.0), no backup, `--no-backup-check` alone, a backup taken by the script, an old backup; the dry run, which changed nothing | 7 | PASS |
| Upgrade 0.1.0 → 0.2.0 under traffic (37 s): migration logged, schema 2, the safety copy holds schema 1, keys, settings, domains, mailboxes and volumes unchanged, earlier mail kept, old images kept, the tag set; **100 accepted, 100 in the mailbox, 0 duplicated**; port 25 refused for 13.3 s; stopped for 19 s; the mail sent after it received | 11 | PASS |
| The old release on the schema 2 state: refused ("newer than this release knows (1)"), state unchanged | 2 | PASS |
| Rollback by decision keeping the mail (39 s): schema 1, the state equals the one before the upgrade, the mail of the upgrade and the 22 received after it kept | 5 | PASS |
| Upgrade again, 23 messages, full rollback (39 s) under traffic: the 23 gone from the mailbox (as documented), the earlier mail kept, 0 duplicated; the mail accepted until the stop is lost (32), after it kept (49), one deferred copy delivered from the kept queue | 6 | PASS |
| Failing upgrades, each rolled back to a verified 0.1.0: mta unhealthy (F5), migration fails (state untouched, reason in the log), verification fails (extra port); the earlier mail kept; a Postfix change refused without `--replace-queue`, then rolled back | 12 | PASS |
| Single-component release 0.2.0 → 0.3.0 (69 s): only the webmail container changed; the earlier mail kept; volumes never removed | 5 | PASS |

Earlier runs: run 3 (`cases-run3.md`) found F3; run 5 had 8 failures, all
F4 (counting before Postfix's retry) and F5 (the message), fixed.

### 4. The release refusal (`gate-demo.txt`)

The workflow's test and publish stages, run in their order on the build host
(`prototype/tests/e5-09/gate-demo.sh`, release 0.1.0; in the workflow,
`needs:` is what stops the publish job, here the shell's `&&`):

- **A. a scenario that fails on purpose** (scenario 99, only in the demo):
  the release's images started by digest, each checked against the manifest,
  the suite failed: "FAILED: the scenario suite"; the publish stage was not
  reached: **no release file was made**.
- **B. the same without it** (scenario 21 and the full audit, to keep it
  short: the full suite ran on the laptop): suite passed, the audit 93 checks
  and 0 failed, the audit's own test 0 failed cases, "RELEASE TEST PASSED";
  then `SHA256SUMS`, the kit and the manifest were made.

The bundles were made by `builder.sh` with the same script; the bills of
materials and the scan by `make-release.sh --sbom`, as the publish job
calls it (F9).

### 5. Acceptance status

| Criterion | Status |
|---|---|
| P9: N → N+1 with a migration, under traffic: data, keys, queue, settings kept, verified; rollback to N verified; no message lost or duplicated but the documented ones | **PASS** on the Docker-in-Docker test host (Alpine); pending: test host (Ubuntu 24.04, Debian 12) |
| P8 (offline): a clean host with no registry and no internet installs from the bundle and passes verification | **PASS** (`--network none` Docker-in-Docker host); pending: test host |
| The release workflow creates the release from a tag, refuses when a stage fails, produces the manifest, bundle, checksums, bills of materials and scan | **PASS**: tag `v0.1.0` (commit 3600f6d) made release 0.1.0 on GitHub (gate, test, publish all green): kit, bundle (384 MB) and its `.sha256`, manifest (every image by digest), bills of materials and scan, `SHA256SUMS` (checked after download). The refusal: demonstrated on the build host (a failing scenario, no release file) |
| The bundle loader refuses a damaged bundle and a mismatched digest | **PASS** |
| The upgrade script refuses without a recent backup, refuses an unsupported jump, never removes volumes | **PASS** |
| A state file from a newer schema is refused with a clear message | **PASS** |
| Version scheme, release process, release notes template written | **PASS** (`docs/RELEASE.md`, `release/RELEASE-NOTES.template.md`, `docs/UPGRADE.md`) |
| Signing | **off** (hook in place): the method is the owner's decision |
| Full scenario suite (admin changed) | **PASS**: 38 of 38 scenarios on the laptop's release stack (`suite-release.txt`); compose checks pass; settings checks 25 of 25 on Linux as an ordinary user |
| Evidence in `docs/evidence/E5-09/` | **PASS** |
