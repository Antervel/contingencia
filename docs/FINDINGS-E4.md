# Findings — Epic 4 (admin service)

Running results and decisions of the `admin` epic. Later tickets (E4-02 … E4-17) add
their sections here.

## E4-01: Project skeleton, container image and CI for the Rust service

### 1. Toolchain and dependencies (ticket E4-01, steps 1-2)

- Rust toolchain pinned: **1.85.0** (rustup default and `rust-version = "1.85.0"` in
  `admin/Cargo.toml`; build image `rust:1.85-slim`, final image `debian:trixie-slim`,
  the Debian release recorded in Epic 1). Toolchain version recorded here per ticket
  E4-01 requirement.
- Dependencies added by this ticket, each with its line in `admin/DEPENDENCIES.md`:
  `anyhow` (errors in `main`/handlers), `axum` (HTTP server and routing), `thiserror`
  (library error types), `tokio` (async runtime + signal handling), `tracing` and
  `tracing-subscriber` (logging).
- Dependency check for CI: **cargo-deny** (`cargo install --locked cargo-deny`, then
  `cargo deny check` for known vulnerabilities and license problems); the choice is
  recorded here and the stage fails on a known vulnerability, with a documented way to
  accept one temporarily (to be recorded at the ticket that introduces a finding).

### 2. Service behaviour (ticket E4-01, steps 3-5)

- `admin/src/main.rs` reads its configuration only from environment variables:
  `CONTINGENCY_INTERNAL_DOMAIN` (**required**, the install-time internal mailbox
  domain L, technical.md section 4.3), `CONTINGENCY_DATA_DIR` (default
  `/data/config`), `CONTINGENCY_KEYS_DIR` (default `/data/dkim-keys`), `CONTINGENCY_BIND`
  (default `0.0.0.0:8080`), `CONTINGENCY_PROJECT` (default empty), `CONTINGENCY_LOG_LEVEL`
  (default `info`), `CONTINGENCY_DOCKER_SOCKET` (default `/var/run/docker.sock`).
- The service **refuses to start**, with a clear message and a non-zero exit code, when
  `CONTINGENCY_INTERNAL_DOMAIN` is missing or invalid (empty or whitespace-containing).
- Logging: `tracing` + `tracing-subscriber`, plain readable line format on standard
  output, env-filter from `CONTINGENCY_LOG_LEVEL`; convention that no code logs a
  password, a hash, a key or a request body (enforced by code review, tests added in later
  tickets).
- Web server: `axum`; one unauthenticated route `GET /healthz` returning only the word
  `ok` and a success status; no version, no details.
- Clean shutdown: graceful (`tokio::signal` ctrl-c + SIGTERM via `tokio::select!`, then axum
  graceful shutdown); behavior of an in-progress apply on this signal is deferred to E4-09
  (ticket decides, documented with a comment). First version of the shutdown future awaited
  `ctrl_c()` before handling SIGTERM (sequential) and did not stop within the grace period; it
  was fixed during E4-01 and re-verified (`docker compose stop admin` → exit in ~0.7 s, exit
  code 0).

### 3. Container image (ticket E4-01, steps 4-5)

- Multi-stage build: build stage `rust:1.85-slim` (pinned toolchain image, compiles with
  the committed `Cargo.lock` via `cargo build --release --locked`); final stage
  `debian:trixie-slim` with the binary, the templates and the static files, and nothing
  else (no compiler, no source, no Rust libraries).
- Runtime user: non-root `admin` (uid/gid 9999 via `--user-group`) created in the final image;
  Docker socket access granted through the compose supplementary group (`DOCKER_GID`, safe
  default `978` — the value of the host Docker group group in this lab, `docker:x:978:...`;
  the installer must set `DOCKER_GID` to the value of their own Docker group, see
  `admin/README.md`). `useradd` warns that uid 9999 is greater than `SYS_UID_MAX` (999) of a
  system user; the user is created and used anyway (deterministic uid is wanted for file
  ownership).
- Because the socket is effectively root on the host, running as non-root is **defense in
  depth only, not a security boundary** (technical.md section 7).
- Final image size: **~121.6 MiB** (127587867 bytes) at the time of the first successful
  build; file list: `/usr/local/bin/admin` (2944576 bytes), `/usr/local/share/admin/`
  (`static/`, `templates/`), `/data/{config,dkim-keys}/` (runtime state dirs); no source, no
  compiler, no Rust library directories in the final image.
- Verified in the running container: `docker compose exec admin id` → `uid=9999(admin)
  gid=999(admin) groups=999(admin),978`; the Docker socket is mounted
  (`/var/run/docker.sock`, group 978, rw-rw-rw) into `admin` and into no other service; the
  final image contents were listed with an explicit entrypoint (`/bin/sh`) because the service
  itself has no shell commands.

### 4. Compose (ticket E4-01, step 6)

- `admin` added to `compose.yaml` and `compose.release.yaml` with: docker socket mounted
  and no other service (later tickets), config volume read-write here
  (`config:/data/config`), keys volume read-write here (`dkim-keys:/data/dkim-keys`), port
  published only on the internal interface (`127.0.0.1:18080->8080` in the prototype compose
  file because the prototype publishes the webmail on `127.0.0.1:8080`; `127.0.0.1:8080:8080`
  in the release stack where webmail is not published), stop grace period 30s, health check
  through the health route, and start-first ordering (`admin` first; `mta`, `imap`, `dkim` wait
  for it to be healthy; `webmail` waits for `imap`/`mta`).
- The Docker socket mount (`/var/run/docker.sock:/var/run/docker.sock`) and the `group_add`
  (`${DOCKER_GID:-978}`) were added during the E4-01 run; the E4-01 acceptance check
  `docker compose config` confirms the socket is mounted into `admin` and into no other
  service.

### 5. Pipeline (ticket E4-01, step 7)

- New `rust-fast` job: checkout, pinned Rust toolchain (1.85.0), `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo install --locked
  cargo-deny` + `cargo deny check`.
- `admin` added to the build matrix (one line: `- image: admin / dockerfile: admin/Dockerfile`).
- Build caching via Docker Buildx GitHub Actions cache (`cache-from: type=gha`,
  `cache-to: type=gha,mode=max`) on the build-push step.
- Fast stage gating: `build` now `needs: rust-fast`.

### 6. Result of hypothesis A0 (skeleton is buildable and healthy)

- **A0: PASS** with the recorded results below.
- Fast stage (run inside the official `rust:1.85-slim` image, since the lab host has no C
  linker): `cargo fmt --check` → OK; `cargo clippy --all-targets -- -D warnings` → OK
  (`Finished dev profile ... in 1m53s`, no warnings); `cargo test` → **1 passed, 0 failed**
  (test: `tests::config_defaults_are_present`).
- Build times: cold (`docker compose build admin --no-cache`) → **4m01s**; cached rebuild
  (`docker compose build admin`) → **3.2s**.

### Outputs

- `admin/` skeleton, `admin/Dockerfile`, `admin/DEPENDENCIES.md`, `admin/README.md`,
  Compose changes, extended workflow, image size and build times in `docs/FINDINGS-E4.md`.

## E4-02: State model, validation and safe file handling (part 1)

### 1. Part 1 scope (ticket E4-02, part 1)

- Implemented the pure state model and validation: `Settings`, `Mail`, `Domain`,
  `Mailbox`, `StateError`, `SCHEMA_VERSION = 1`, `CATCH_ALL_LOCAL_PART = "_catchall"`,
  limits (`MAX_DOMAINS = 20`, `MAX_MAILBOXES = 1000`, `MAX_NAME_LENGTH = 253`,
  `MAX_LABEL_LENGTH = 63`, `MAX_LOCAL_PART_LENGTH = 64`) and the validators
  (`is_valid_host_name`, `is_valid_domain_name`, `is_valid_dkim_selector`,
  `is_valid_local_part`).
- Validation implemented for: settings (schema version, queue lifetime 1-36500 days,
  submission rate limit > 0, admin password hash, public hostname, main address, internal
  domain L, DKIM selector); mail state (domain rules, no domain equal to L / ending in
  `.invalid` / equal to the public hostname, mailbox local part rules, reserved catch-all,
  duplicates case-insensitive, mailbox/domain limits).
- Whole-state invariants: `Mail::validate(&self, settings)` checks the domain list as a
  whole (count limits); `Domain::validate(&self, settings)` checks one domain with its
  mailboxes.

### 2. Decisions taken in part 1

- Chosen epic limits (open decisions of E4, ticket E4-01/EPIC): maximum **20 domains**
  and **1000 mailboxes**; queue lifetime maximum **36500 days** (100 years); mailbox local
  part maximum **64 characters**.
- `main` is validated as a host name (not necessarily a multi-label domain), which accepts
  the fixture value `main`; the internal domain L must be a domain name (two labels).
- The module carries `#![allow(dead_code)]` for the part-1 API surface consumed by the tests
  and by the upcoming parts (reading, writing, operations).

### 3. Tests (ticket E4-02, part 1)

- 18 unit tests in `admin/src/state/mod.rs`; all pass, including the invalid-input rules
  (uppercase, labels, suffixes, duplicates, catch-all, numbers, selector).

### 4. Result

- E4-02 part 1 done and green in the fast stage (`cargo fmt --check` OK, `cargo clippy
  --all-targets -- -D warnings` OK, `cargo test` 18 passed).

### Outputs

- `admin/src/state/`, the findings for E4-02 part 1 in `docs/FINDINGS-E4.md`.

## E4-02: State model, validation and safe file handling (part 2)

### 1. Part 2 scope (ticket E4-02, part 2)

- Reading layer added on top of the part-1 model: `Settings::from_toml(contents)`,
  `Mail::from_toml(contents)` (content in, model out), `Settings::read(path)` and
  `Mail::read(path)` (file in, model out, via the private `read_state_file` helper:
  unreadable file → `StateError::InvalidStateFile`; not valid UTF-8 → `InvalidStateFile`).
- TOML file shapes: `SettingsFile` (with nested `AdminSettingsFile`), `MailFile`
  (with `DomainFile` and `MailboxFile`). All use `#[serde(deny_unknown_fields)]`:
  an unknown field (typo) is an error; missing required fields are errors; wrong types
  are errors; duplicate keys are TOML parser errors; truncated files are TOML parser
  errors (with line/column in the message, e.g. "TOML parse error at line 6, column 1
  ... missing field `password_hash`").
- Tolerance of harmless variations (ticket E4-02, part 2): comments, blank lines,
  spacing, quoting styles and entry ordering are handled by the TOML parser; CRLF
  line endings are tolerated; upper-case letters in addresses and domains are
  normalized to lower case and reported as a notice, not an error (normalization
  applied to settings values `public_hostname`, `main`, `l_name`, `dkim_selector` and
  to mail `domain` / `local_part` before validation); a byte-order mark is rejected;
  invalid UTF-8 is rejected.

### 2. Decisions taken in part 2

- The byte-order mark is rejected in the content parsers (`from_toml`), so every
  entry point (tests, helper binary, future service code) enforces it; the file reader
  enforces UTF-8 only, keeping the content invariant in one place.
- Whole-state validation (cross-file: domains vs. settings invariants) stays in
  `Mail::validate(&Settings)`; reading one file does not cross-check, the service
  combines the two files and validates the pair (E4-09 will own the combine step).

### 3. Tests (ticket E4-02, part 2)

- Part 2 added tests: upper-case normalization (settings and mail), missing file,
  byte-order mark rejection, CRLF tolerance, upper-case normalization of mail,
  fixture-based loading (valid states: empty, one domain/no mailboxes, disabled
  domain, catch-all on/off; invalid states: unknown schema version, unknown field,
  wrong type, missing required field, truncated file, bad domain equal to L, bad local
  part, duplicate mailbox after normalization), and an arbitrary-text input test
  (no panic, readable error).
- Helper binary `admin/src/bin/check-state.rs` added (`check-state <file>` prints
  `ok` or the problems, exit 0/1/2); verified manually against fixtures and invalid
  inputs (TOML errors carry line/column).

### 4. Result

- E4-02 part 2 done and green in the fast stage: `cargo fmt --check` OK,
  `cargo clippy --all-targets -- -D warnings` OK, `cargo test` → **47 passed, 0
  failed** (46 state-module tests + 1 check-state test).

### 5. Known divergence to be agreed with the epic owner

- `reference/state/settings.example.toml` does not contain the `schema_version`
  field that the E4-02 ticket requires in the state files (the loader therefore
  refuses the reference settings example). Per the ticket acceptance rules, the
  difference must be recorded here and a change to `reference/FORMAT.md` agreed
  with the epic owner before continuing; no change to the reference files was made
  in this ticket.

### Outputs

- `admin/src/state/` (reading part), `admin/src/bin/check-state.rs`, the fixtures
  under `admin/tests/fixtures/`, the findings for E4-02 part 2 in `docs/FINDINGS-E4.md`.

## Next tickets

- E4-02 part 3: writing (canonical output, atomic write, backup, permissions, commit semantics; helper binary `canon-state`).
- E4-02 part 4: operations (pure state-changing functions).
- E4-03: password hashing (Argon2id admin + SHA-512 crypt mailboxes).
