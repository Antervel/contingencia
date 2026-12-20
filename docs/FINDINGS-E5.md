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
- `compose.release-test.yaml`: the test overlay (fixture seed, fake `main`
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
