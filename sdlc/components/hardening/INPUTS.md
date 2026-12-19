# Epic 5 (hardening and packaging): inputs from Epics 1 to 4

The single index of what Epic 5 needs from earlier work. Written by Epic 4,
ticket E4-17. The details are in `docs/FINDINGS-E4.md` (and the earlier
findings files); this page says where to look.

## 1. The containers and their volumes

| Service | Image | Volumes | Notes |
|---|---|---|---|
| `admin` | built (`admin/Dockerfile`) | `config` rw at `/data/config`, `dkim-keys` rw at `/data/dkim-keys`, the Docker socket | Runs as uid/gid 9999; needs the socket's group (`DOCKER_GID`, 0 on Docker Desktop). Starts first; the others wait for it to be healthy. |
| `mta` | built | `config` ro at `/config`, `queue` | `main.cf`/`master.cf` in the image; the settings come from `generated/postfix/settings.cf` through `apply-settings` (start and reload). |
| `imap` | built | `config` ro, `mail` | Helpers `delete-mailbox`, `list-mailboxes`. |
| `dkim` | built | `config` ro, `dkim-keys` ro | The entrypoint saves the key table it starts with (the start-up record read by `dkim-list`); helper `dkim-gen`. |
| `webmail` | upstream Roundcube, pinned | `webmail-db` | Trusted proxy from `CONTINGENCY_TRUSTED_PROXY` (default `terminator`). |
| `config-init` | the dkim image | seeds `config` and `dkim-keys` when empty | Prototype stand-in: seeds the fixture configuration. **Open:** an empty seed for the release stack (E4-11). |

Volumes to back up: `config` (state, journal) and `dkim-keys` (keys) define
the appliance; `mail` holds the copies; `queue` holds mail waiting for `main`.

## 2. Install-time configuration (environment of `admin`)

`CONTINGENCY_INTERNAL_DOMAIN` (L, required), `CONTINGENCY_DATA_DIR`,
`CONTINGENCY_KEYS_DIR`, `CONTINGENCY_BIND`, `CONTINGENCY_LOG_LEVEL`,
`CONTINGENCY_ADMIN_PASSWORD_FILE` and `CONTINGENCY_PUBLIC_HOSTNAME` (initial
administrator without the setup page), `DOCKER_GID` (compose). Without the
password file, a one-time setup code is printed to the admin log at the first
start. `admin set-admin-password` (stdin) resets the administrator's password.

## 3. Network and exposure

- The private network has no fixed subnet (E4, "Network without a fixed
  subnet"). `mynetworks = 127.0.0.0/8`: outside senders reach the client
  domains through the relay tables only (E4, "Relay tables and trusted
  networks").
- The admin interface is plain HTTP, published on 127.0.0.1 (release: 8080,
  prototype: 18080). Port 25 has no TLS yet (`smtpd_tls_security_level =
  none`): E5-04.
- Only `admin` has the Docker socket; what it runs is the fixed list in
  `admin/src/docker/known_commands.rs` (no shell; tested).

## 4. Behaviour Epic 5 relies on

- Reconcile at every start, the write-ahead journal (`docs/JOURNAL.md`),
  SIGTERM stops an apply at the next step boundary and the next start
  completes it; kill tests in `docs/evidence/E4-09/`.
- The mail function does not depend on `admin` at run time: the mail
  services read their files from the volumes; `admin` only writes them and
  reloads. (Epic 5 hypothesis P10 should still prove it with `admin` stopped.)
- Status page conditions and the drift check (E4-14); no restart buttons.

## 5. Open items carried to Epic 5

- The address of `main` has no port; the transport uses port 1025 (the test
  sink). Production needs `main` on port 25 or a configurable port (a state
  format change).
- An empty initial configuration for the release stack (instead of the
  prototype seed).
- The admin image ships bash (`healthcheck`); decide in E5-03 whether to
  remove the shell.
- The operator guide has not been followed by a person who did not write it
  (E4-16 step 2).
- The scenario suite was run on a Windows host with Git Bash; the notes for
  that host are in `prototype/tests/README.md`.

## 6. Tests and commands

- Unit tests: `cd admin && cargo test` (with `--features failpoints` for the
  kill build).
- Whole-stack tests: `docker compose --profile stacktest run --rm stack-test`
  (names after it select tests; `stack_random_kills` runs 100 kills).
- Scenarios: `sh prototype/tests/run-all.sh` (68 and up drive the admin
  interface; `--only <n>` for one).
- CI: `.github/workflows/images.yml` (fast stage, build matrix with `admin`,
  the scenario suite on the release stack, publish on `main`).
