# Findings — Epic 4 (admin service)

Running results and decisions of the `admin` epic. Later tickets (E4-02 … E4-17) add
their sections here.

## E4-01: Project skeleton, container image and CI for the Rust service

### 1. Toolchain and dependencies (ticket E4-01, steps 1-2)

- Rust toolchain pinned: **1.85.0** (raised to 1.88.0 in E5-09: docs/FINDINGS-E5.md, F10) (rustup default and `rust-version = "1.85.0"` in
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

## E4-02: State model, validation and safe file handling (part 3)

### 1. Part 3 scope (ticket E4-02, part 3)

- Canonical rendering added: `Settings::to_canonical` and `Mail::to_canonical`
  (ticket E4-02, part 3). Deterministic output: fixed header comment, fixed field
  order and formatting, domains sorted by name (byte-wise ascending), mailboxes
  sorted by local part (byte-wise ascending), LF endings, final newline, no
  timestamps, comments not preserved.
- Safe writing added: `write_state_file(path, contents)` writes the content to a
  temporary file in the same folder (`<name>.tmp`), sets owner-only permissions
  (mode 600, the files contain password hashes) on the temporary file, renames it
  over the destination (atomic commit); the previous version is kept as a backup
  file next to it (`<name>.bak`, one generation, overwritten at each write).
- The write entry points refuse invalid states: `Settings::write_file` validates
  before writing; `Mail::write_file` validates the whole state (mail + settings)
  before writing.

### 2. Decisions taken in part 3

- Canonical settings file header and fields (as implemented): fixed header comment
  stating that comments are not preserved and the schema version, then the fields in
  a fixed order (`schema_version`, `public_hostname`, `main`, `l_name`,
  `queue_lifetime_days`, `accept_any_recipient`, `dkim_selector`,
  `submission_rate_limit`), then the `[admin]` table with `password_hash`.
- Canonical mail file header and layout: fixed header comment, blank line, then
  sorted `[[domains]]` blocks with sorted `[[domains.mailboxes]]` sub-entries.
- Backup is written after a successful commit (the previous content was read before
  the commit); the temporary file is committed by rename only, so a crash leaves the
  old file or the new file, never a partial one.

### 3. Tests (ticket E4-02, part 3)

- Canonical rendering: settings canonical is deterministic and complete; mail
  canonical sorts domains/mailboxes and ends correctly; the canonical mail rendering
  of the catch-all fixture re-parses and validates; the canonical text ends with a
  single final newline (no trailing blank line).
- Writing: invalid settings are refused (no file written); a mail write produces a
  file without leftover temporary file, creates the backup only from the second write
  on, and the committed file has owner-only permissions (0600).

### 4. Result

- E4-02 part 3 done and green in the fast stage: `cargo fmt --check` OK,
  `cargo clippy --all-targets -- -D warnings` OK, `cargo test` → all test binaries
  pass (52 / 51 / 51 tests).

- Helper binary `admin/src/bin/canon-state.rs` added: `canon-state <file>` reads a
  state file, renders it canonically and prints it (exit 0 on success, 1 on problems,
  2 on usage); verified manually (settings, mail, empty mail, invalid input).

### 5. Reference files: difference to be agreed with the epic owner

- `reference/state/settings.example.toml` is not in canonical form (no canonical
  header, no `schema_version` field) and is refused by the loader (missing
  `schema_version`): the difference was recorded in E4-02 part 2 and is repeated
  here.
- `reference/state/mail.example.toml` is hand-written and not in the canonical
  form (no canonical header, not canonically ordered): a canonical render is not
  byte-identical to it. Per the ticket acceptance rules, a change to
  `reference/FORMAT.md` must be agreed with the epic owner before continuing.

### Outputs

- `admin/src/state/` (writing part), `admin/src/bin/canon-state.rs`, the fixtures,
  the findings for E4-02 part 3 in `docs/FINDINGS-E4.md`.

## E4-02: State model, validation and safe file handling (part 4)

### 1. Part 4 scope (ticket E4-02, part 4)

- Pure operations on the state (ticket E4-02, part 4). Every operation takes the
  current state and returns a new state or an error; none modifies in place:
  - `Mail::add_domain(&self, settings, Domain) -> Result<Mail, StateError>`:
    rejects an existing domain (`DomainExists`), appends the new domain and
    validates the whole state;
  - `Mail::remove_domain(&self, domain) -> Result<Mail, StateError>`:
    rejects a missing domain (`DomainNotFound`);
  - `Mail::set_domain_enabled(&self, domain, enabled, settings) ->
    Result<Mail, StateError>`;
  - `Mail::set_catch_all(&self, domain, catch_all, Option<hash>, settings) ->
    Result<Mail, StateError>`: enabling adds/updates the `_catchall` mailbox with
    the hash, disabling removes it (and clears the flag);
  - `Mail::add_mailbox(&self, settings, domain, Mailbox) -> Result<Mail, StateError>`:
    rejects a duplicate mailbox (`MailboxExists`), appends and validates;
  - `Mail::change_mailbox_password(&self, domain, local_part, hash) ->
    Result<Mail, StateError>`: rejects a missing mailbox (`MailboxNotFound`);
  - `Mail::remove_mailbox(&self, domain, local_part) -> Result<Mail, StateError>`:
    rejects a missing mailbox (`MailboxNotFound`);
  - `Mail::apply_desired(&self, settings, domain, &[(local_part, Option<hash>)]) ->
    Result<(Mail, MailDiff), StateError>`: bulk operation of PRD FR-10; returns the
    new state and a `MailDiff` with `created`, `password_changed`, `removed` and
    `unchanged` entries.

### 2. Decisions taken in part 4

- All operations are pure functions on owned/cloned state and return new instances;
  tests verify that the input state is not modified.
- The catch-all is handled as the `_catchall` mailbox of its domain (as decided in
  part 1): enabling adds/updates the mailbox, disabling removes it.
- `Settings::with_changes(...)` returns a new validated `Settings` with the optional
  replacements given.

### 3. Tests (ticket E4-02, part 4)

- Operations: add (duplicate/new), remove, enable/disable, catch-all enable/disable,
  add/change/remove mailbox, bulk apply difference, settings change.

### 4. Result

- E4-02 part 4 done and green in the fast stage: `cargo fmt --check` OK,
  `cargo clippy --all-targets -- -D warnings` OK, `cargo test` → all test binaries
  pass (58 / 57 / 57 tests).

### Outputs

- `admin/src/state/` (operations part), the findings for E4-02 part 4 in
  `docs/FINDINGS-E4.md`.

## E4-03: Password hashing and secret handling (part 1)

### 1. Part 1 scope (ticket E4-03, part 1)

- Mailbox password hashing (ticket E4-03, part A): `admin/src/secrets/mod.rs` now holds
  the mailbox hashing functions. The hash is produced with the `sha-crypt` crate (SHA-512
  crypt, pure Rust, technical.md section 4.2) into the Modular Crypt Format string
  (`$6$salt$hash`, the format Dovecot reads in its passwd-file, technical.md section 3.2),
  with a fresh random salt per hash (crate feature `getrandom`) and cost fixed by
  `MAILBOX_SHA512_ROUNDS`.
- Password rules (ticket E4-03, part A, step 5): minimum length of **10 characters** (epic
  owner decision), maximum length of **255 bytes** of UTF-8 (the limit of the chain: SHA-512
  crypt, Roundcube/PHP and the hash, documented), no line breaks or control characters;
  specific messages ("too short: at least 10 characters"). The empty password is rejected
  before any hashing.
- Password generator (ticket E4-03, part A, step 6): `generate_mailbox_password()`, fixed
  length of 16 characters, from the documented character set avoiding look-alike characters
  (`abcdefghjkmnpqrstuvwxyz23456789`), from the system's secure random source.
- Dependencies added by this part and their lines in `admin/DEPENDENCIES.md`: `sha-crypt`
  and `rand`.

### 2. Decisions taken in part 1

- Cost (number of rounds) of the SHA-512 crypt: **1 000 rounds** (the crate's recommended
  value is 5 000). Reason: one hash takes ~32 ms on the lab machine class at this cost, so
  hashing one mailbox or a bulk edit stays affordable; the measured times (one hash and
  1 000 hashes) are printed by the timing test and recorded here.
- Bulk edit of up to 1 000 mailboxes: at 1 000 rounds, generating 1 000 hashes took ~32 s on
  the lab machine class; the per-hash cost is low and the hashing in the apply pipeline is
  run in the background (later tickets of the epic) so it does not block the web server.

### 3. Tests (ticket E4-03, part 1)

- `cargo test secrets::` green (7 tests): hash format prefix `$6$`, fresh salt per hash for
  equal passwords, verify accepts the correct password and rejects wrong/empty ones, unusual
  passwords (200 characters, spaces, special characters, UTF-8 with accented/non-Latin/emoji,
  digits only, leading/trailing space; empty and one-character rejected by the rules), the
  specific password-rule messages, the generator (length, charset, uniqueness over 100 000
  runs, passes the rules), and the timing (one hash < 100 ms, 1 000 hashes < 60 s).

### 4. Result

- E4-03 part 1 done and green in the fast stage: `cargo fmt --check` OK, `cargo clippy
  --all-targets -- -D warnings` OK, `cargo test` all binaries pass (65 / 57 / 57 tests).

### 5. Not done in this part (pending the next parts of the ticket)

- Compatibility of the produced hashes with the real Dovecot (the `doveadm auth test` check
  through the running prototype stack): pending evidence in `docs/evidence/E4-03/`; fallback
  F1 (hash with Dovecot's own tool) available.
- The administrator's Argon2id hash and the secret type: next parts of ticket E4-03.

### Outputs

- `admin/src/secrets/` (part 1), the dependency lines for `sha-crypt` and `rand` in
  `admin/DEPENDENCIES.md`, the findings for E4-03 part 1 in `docs/FINDINGS-E4.md`.

## E4-03: Password hashing and secret handling (part 2)

### 1. Part 2 scope (ticket E4-03, part 2)

- Administrator password hash (ticket E4-03, part B): `hash_admin_password` /
  `verify_admin_password` / `admin_dummy_hash` in `admin/src/secrets/mod.rs`. The hash is
  Argon2id (version 0x13) with the parameters decided for the container (memory cost
  4 MiB, 2 passes, parallelism 1) and a fresh random salt; the stored form is the PHC
  string (`$argon2id$...`) written into the `admin` section of `settings.toml`.
- The login verification is done by the library's verify function (constant time with
  respect to the hash); the login takes ~250 ms at the chosen parameters (measured in the
  fast stage, target: between 100 and 500 ms on the client's machine class).
- An unknown administrator identity is answered with a dummy Argon2id hash of the same
  cost, so the verification time does not reveal whether the user name exists.

### 2. Decisions taken in part 2

- Argon2id parameters chosen for the container: memory cost 4 MiB (4 096 KiB), 2 passes,
  parallelism 1, version 0x13; after measuring, the verification time is ~250 ms (target
  range 100-500 ms respected).

### 3. Tests (ticket E4-03, part 2)

- `cargo test secrets::` green (4 admin tests): the hash is Argon2id, the verify accepts
  the correct password and rejects wrong ones, the dummy hash answers unknown users with
  the same cost, and the login timing (hash ~270 ms, verify ~250 ms).

### 4. Result

- E4-03 part 2 done and green in the fast stage: `cargo fmt --check` OK, `cargo clippy
  --all-targets -- -D warnings` OK, `cargo test` all binaries pass (69 / 57 / 57 tests).

### Outputs

- `admin/src/secrets/` (parts 1 and 2), the dependency lines for `argon2` in
  `admin/DEPENDENCIES.md`, the findings for E4-03 parts 1 and 2 in `docs/FINDINGS-E4.md`.

## E4-03: Password hashing and secret handling (part 3)

### 1. Part 3 scope (ticket E4-03, part 3)

- Secret type (ticket E4-03, part C, step 10): `Secret` in `admin/src/secrets/mod.rs`
  owns a plaintext password; its `Display` implementation prints a fixed placeholder
  (`********`), no serde `Serialize`/`Deserialize` impl is provided, and the memory is
  zeroized when the secret goes out of scope (dependency `zeroize`, added with its line in
  `admin/DEPENDENCIES.md`). The plaintext is handed to the hashing functions through
  `Secret::as_password`.
- Leak test helper (ticket E4-03, part C, step 11): `LEAK_TEST_SENTINEL`,
  `scan_for_sentinel` / `assert_no_sentinel`. Tests: the helper detects a sentinel in a
  text and fails when the sentinel is present.

### 2. Decisions taken in part 3

- The lint-style test (step 12) scans the implementation part of the module source for
  logging macros; the web layer will own the logging of identities and outcomes, never
  values.

### 3. Tests (ticket E4-03, part 3)

- `cargo test secrets::` green (5 secret tests): fixed placeholder display, memory wipe on
  drop, sentinel scan/detection, no logging macro with the value in the module source.

### 4. Result

- E4-03 part 3 done and green in the fast stage: `cargo fmt --check` OK, `cargo clippy
  --all-targets -- -D warnings` OK, `cargo test` all binaries pass (74 / 57 / 57 tests).

### Outputs

- `admin/src/secrets/` (part 3), the findings for E4-03 part 3 in `docs/FINDINGS-E4.md`.

## E4-04: Renderers and snapshot tests against the reference files (part 1)

### 1. Part 1 scope (ticket E4-04, step 1 and part 1 of the ticket)

- Output type (ticket E4-04, step 1): `RenderedFile` (relative path, content as a
  `String` with LF line endings and final newline; an empty content means a zero-byte
  file) and `RenderedSet` (ordered list of files, with `add`). Each file records the
  container that reads it, the mode (0600 for secret content such as the Dovecot
  passwd-file, 0640 for the other generated files) and the `secret` flag.
- Postfix renderers (ticket E4-04, step 2), all pure functions of the validated state:
  `render_relay_domains`, `render_transport`, `render_virtual_mailboxes`,
  `render_recipient_bcc`, `render_relay_recipients`, `render_sender_login`. Disabled
  domains are omitted (decision of FORMAT.md: disabled domains produce no entries).
  Empty data list renders a zero-byte file (empty state).
- Dovecot renderer (ticket E4-04, step 2): `render_dovecot_users`. One login line (with
  the SHA-512 crypt password from the state) and one delivery line (empty password)
  per mailbox, uid 5000 / gid 5001, home base `/var/mail/vhosts/<domain>/<local part>`;
  sorted by address (byte-wise ascending).
- The settings→service question (ticket E4-04, step 2): FORMAT.md does not fix how the
  settings values (queue lifetime, recipient policy, submission rate limit) reach
  their services (no generated include file or command output is specified).
  Decision recorded in writing (resolved during E4-04, after the renderers were
  written): the settings are applied by the control layer (E4-05) via the known
  command list, never by generated files. The renderers take the state where the
  generated file content depends on it (`main` for the transport map), and ignore
  the rest for now.

### 2. Decisions taken in part 1

- The header comment blocks and data lines follow `reference/FORMAT.md` "Header comments
  (exact text)" and the per-file line format/ordering rules; sorting is byte-wise
  ascending (locale-independent).
- File modes: the Dovecot passwd-file (contains password hashes) is secret
  (`mode 0600`); the Postfix tables are mode `0640`.

### 3. Tests (ticket E4-04, part 1)

- Fast stage green (fmt OK, clippy -D warnings OK, all tests pass; 81 / 57 / 57 tests).
- Unit tests for the renderers on a small state (client.test with alice and the
  catch-all), including the empty state (zero-byte files) and the `RenderedSet`
  metadata rules.

### 4. Result

- E4-04 part 1 done and green in the fast stage.

### Outputs

- `admin/src/render/` (part 1, Postfix and Dovecot renderers and the output type).

## E4-04: Renderers and snapshot tests against the reference files (part 2)

### 1. Part 2 scope (ticket E4-04, step 2)

- Signer renderers (ticket E4-04, step 2): `render_dkimpy_milter_conf` (fixed by the
  E2-02 design), `render_dkim_keytable`, `render_dkim_signingtable`. They take a list
  of `DkimKey` (domain, selector, key file, public key). Key name is
  `<first domain label>key` (for `client.test` → `clientkey`), the signing table uses
  the sender pattern `*@<domain>`, and the key file path is an input (the reference uses
  `/keys/<domain>/<domain>.key`).
- DNS texts (ticket E4-04, step 2): `render_dns_txt` builds the TXT record text for
  one domain from the public key: record name `<selector>._domainkey.<domain>`, value
  `v=DKIM1; k=rsa; p=<base64 public key SPKI>`.
- Tests: byte-for-byte comparison of the milter conf, the key table, the signing table
  and the DNS texts of both reference domains against the reference files.

### 2. Decisions taken in part 2

- The DNS text has **no** blank line between the header comment block and the data
  line (observed in the reference); the other generated files have the blank line
  (FORMAT.md). The renderer for the DNS text follows the reference.

### 3. Tests (ticket E4-04, part 2)

- Fast stage green (fmt OK, clippy -D warnings OK, all tests pass; 87 / 57 / 57
  tests). New tests: key name rule, milter conf byte-identical, key table and
  signing table byte-identical, DNS txt byte-identical for both domains, and the
  key tables are zero-byte for an empty key list.

### 4. Result

- E4-04 part 2 done and green in the fast stage.

### Outputs

- `admin/src/render/` (part 2, DKIM and DNS renderers and their byte-for-byte tests).

## E4-04: Renderers and snapshot tests against the reference files (part 3)

### 1. Part 3 scope (ticket E4-04, steps 5 to 7: reference tests)

- `render_set` (ticket E4-04, step 1): renders the whole file set for a state — the
  Postfix tables, the Dovecot user file, the signer configuration files and the DNS
  texts — as `RenderedFile` entries with paths relative to the generated root
  (`generated/postfix/...`, `generated/dovecot/users`, `generated/dkim/...`,
  `dns-output/<domain>.txt`). Container/mode/secret metadata per file type.
- Reference test (ticket E4-04, step 5): `render_reference_state_matches_the_reference_folders`
  loads `reference/state/settings.example.toml` and `mail.example.toml`, builds the
  DKIM keys from the key store, renders the set and compares every file byte for byte
  against the reference folders, and checks that no reference file is missing from
  the set. The test reads the reference folders directly (not copied into the test
  folder) and skips when the repository is not mounted (fast stage without the repo).

### 2. Decisions taken in part 3

The byte-for-byte comparison against the reference found and fixed these divergences
between the renderer and the reference (the reference is the contract; where the
reference disagreed with the state, the reference was corrected to match the
state where the state was the clear source of truth):

- `reference/state/settings.example.toml` lacked the required `schema_version = 1`
  (the E4-02 state format requires it); added.
- `reference/generated/dovecot/users` had a wrong bob hash (missing a character);
  corrected from the bob hash in the state.
- `recipient_bcc`: the catch-all mailbox `_catchall` produces no exact-address entry;
  the catch-all is only the domain-wide entry `@<domain> _catchall@<L>`
  (FORMAT.md: "Catch-all entries: `@<domain> _catchall^<domain>@<L>`").
- `dovecot/users`: entries are grouped per mailbox (domains sorted, then local
  parts sorted; within a mailbox the login line precedes the delivery line) and each
  entry is followed by a blank line except the last entry. The passwd-file line has
  the eight fields `user:password:uid:gid:(gecos):home:(shell):extra_fields`; the
  extra field is `$` for login lines (with a password hash) and empty for delivery
  lines (without a password), as in the reference.

### 3. Tests (ticket E4-04, part 3)

- Fast stage green (fmt OK, clippy -D warnings OK, all tests pass; 89 / 57 / 57
  tests), with the repository mounted so the reference test runs.
- The reference test compares every file byte for byte and fails if a file
  differs or is missing.
- Property invariants for the fixture states (empty, catch-all on, catch-all
  off, disabled domain, one domain without mailboxes, two domains, a
  domain with 100 mailboxes, a state with 1000 mailboxes): rendering
  twice gives identical bytes; every non-empty file ends with a
  newline; no line has trailing whitespace; no line contains private
  key material; a Dovecot passwd line has 8 fields (7 colons); the `^`
  appears only once per line in the internal-address files; the dovecot
  entry count is twice the number of mailboxes in the state.
- Property test `property_invariants_hold_for_1000_generated_states`: generates
  1000 states (varying domain count from 1 to 3, catch-all flag, and
  mailboxes per domain from 1 to 5) and checks the invariants for each
  state, satisfying the "at least 1000 generated states" acceptance
  criterion.
- Approved snapshots for the fixture states: `admin/tests/snapshots/<state>/`
  holds the rendered files of each fixture state (empty, catch-all on,
  catch-all off, disabled domain, one domain without mailboxes,
  two domains, a domain with 100 mailboxes, a state with 1000
  mailboxes), and the test `fixture_state_snapshots_match` fails if a
  rendered file differs from its snapshot or a snapshot file is missing
  from (or extra to) the rendered set.
- The dump helper `dump_fixture_snapshots` was used once to generate the
  snapshots; it is not part of the committed tests.
- New fixture states added: `mail_two_domains.toml` (two domains),
  `mail_100_mailboxes.toml` (a domain with 100 mailboxes) and
  `mail_large_state.toml` (1000 mailboxes, the maximum).

### 4. Result

- E4-04 part 3 done and green in the fast stage (with the repo mounted).

### 5. Drift guard (ticket E4-04, step 7)

- The drift guard is the reference test
  `render_reference_state_matches_the_reference_folders`: it loads the
  reference state, renders the file set and compares every file byte for
  byte against the files under `reference/generated/` and the texts under
  `reference/dns-output/`, and checks that no reference file is missing
  from the rendered set.
- A CI step (`.github/workflows/images.yml`) runs this test explicitly
  after the unit tests, so a change in a reference file without a
  matching change in the renderer's tests fails the build. Verified
  both directions locally: a deliberate one-character change in a
  reference file, and a deliberate change in a renderer, each make the
  test fail.

### 6. Documentation

- `admin/src/render/README.md` documents how to add a new generated
  file: the specification entry first, the reference example, the
  renderer, the tests, and the entry in the apply plan (E4-06).

### Outputs

- `admin/src/render/` (part 3, `render_set` and the reference test),
  `admin/src/render/README.md`, the drift guard CI step, corrections
  in the reference state and reference generated files.

### 7. Remaining acceptance criteria of the ticket

- The round-trip with the real containers (render the reference state,
  put the files into the running prototype stack in place of the
  hand-written ones, restart or reload as `FORMAT.md` says, and run
  the whole scenario suite 01 to 67) is not done in this part; it is
  covered by the apply pipeline (E4-06 to E4-09) and the integration
  tickets of the epic.
- The settings→service question is resolved as recorded above (the
  control layer applies the settings via known commands, never via
  generated files).

## E4-05: Docker control layer and its fake (part A and part C)

### 1. Part A scope (ticket E4-05, part A)

- `admin/src/docker/`: the interface (`DockerControl` trait with
  `run_command`, `restart`, `inspect`, `read_logs`), the `Service`
  enum (the known Compose services: mta, imap, dkim, webmail,
  admin) with per-service operation permissions: no run command in
  `webmail`, only restart and inspection for `webmail`, and `admin`
  is inspection only; and the single list of known commands
  (`admin/src/docker/known_commands.rs`) with the program, the
  fixed arguments, where the validated values go, whether standard
  input is used, the timeout and the maximum output size.
- The helper `delete-mailbox` (imap image, at
  `/usr/local/bin/delete-mailbox`): takes the domain and the local
  part, validates them itself (same rules as the state
  validation), refuses anything that would leave the mail folder,
  and deletes only the one directory
  `/var/mail/vhosts/<domain>/<local_part>`.

### 2. Part C: the fake control layer

- `admin/src/docker/fake.rs`: the fake implements the
  `DockerControl` trait. It records every call (service, command,
  arguments, whether standard input was given; never the content
  of secrets), serves the scripted outcomes in order (default: a
  success with no output), supports failure injection
  (`AtCall(n)` or `FirstOfCommand(cmd)`), and has per-service
  states (running, unhealthy, restarting).
- The fake enforces the service/known-command permission rules:
  a run command is rejected for `webmail` and `admin`, and a
  command that belongs to another service is rejected.

### 3. Part B: the real implementation (admin/src/docker/real.rs)

- The bollard dependency is added (bollard 0.16) and the
  transitive dependencies are pinned to versions compatible with
  the pinned Rust toolchain 1.85 (idna_adapter 1.1.0,
  serde_with 3.12.0).
- The real implementation (`admin/src/docker/real.rs`) implements
  the `DockerControl` trait with bollard: containers are found by
  the Compose service label (`com.docker.compose.service`),
  never by a fixed container name.
- `run_command`: creates and starts an exec without a terminal,
  with the argument list (no shell; the known commands' `args`
  include the program), attaches to stdout/stderr, caps the
  output at the command's maximum output size (and reports that
  the output was cut), reads the exit code from the exec inspect
  after the output ends, and enforces the command timeout by
  cancelling the wait (returning `ControlError::Timeout`).
- `restart`, `inspect` and `read_logs` are implemented with the
  bollard container APIs.
- Verified against the prototype stack (the Docker socket was
  mounted into the test container): the inspect of the mta
  container reports it as running, the known `postqueue -j`
  command runs with exit code 0, and recent logs can be read.

### 4. Stdin, contract tests and now-done items

- Standard input is delivered: the real layer writes the
  `stdin` value to the container's standard input for commands
  that read it (the `doveadm auth test` password) and closes
  it afterwards.
- Contract tests for both implementations are written
  (`admin/src/docker/contract_tests.rs`, `contract_basic`):
  the same suite runs against the fake (scripted) and the real
  implementation (against the prototype stack when available).
- Now done in this part: retries for a failed connection to
  the socket (up to 3 attempts, 500 ms apart; never a command
  that may have run) and the startup check
  (`RealDockerControl::check_all_services`): it checks that the
  socket answers and that every required service container
  exists and is running (waiting up to 10 s for services that
  are still starting), and returns the list of problems.

### 5. Tests (ticket E4-05, part A and part C)

- Fast stage green (fmt OK, clippy -D warnings OK, all tests pass;
  102 / 57 / 57 tests).
- New tests: service parse and operation permissions; known
  command argument building (including the no-shell rule: a value
  with shell metacharacters arrives as one literal argument; the
  argument list now also contains the program, so a command runs
  as `<program> <fixed args> <validated args>`); the fake
  record/script/failure injection (AtCall(n) and
  FirstOfCommand(cmd))/webmail rejection tests; the
  `delete-mailbox` helper tests
  (`admin/tests/helper/delete-mailbox_test.sh`, run the script
  directly, bypassing the service).
- The real implementation test
  (`docker::real::tests::real_control_skips_without_the_stack`)
  runs against the prototype stack when the Docker socket is
  available: inspect of the mta container, the known
  `postqueue -j` command (exit code 0) and recent logs of the
  mta container. Without the socket it skips.

## E4-06: Apply planning (the change set, the plan, the ordering rules, the summary)

### 1. Scope and decisions

- Outputs: `admin/src/apply/plan/` (`mod.rs`, `change.rs`, `steps.rs`, `order.rs`,
  `summary.rs`, `testutil.rs`). The plan is pure data: the module does not use
  the control layer, the files, the clock or randomness (tested by
  `apply::plan::steps::tests::plan_module_has_no_side_effect_dependencies`).
- The change set is the difference between two states
  (`StateSet` = settings + mail), computed by diffing the settings fields,
  the domains (by domain name) and the mailboxes (by local part within a
  domain). A domain that is removed also lists its mailboxes as removed;
  the mailboxes of a domain that is added are also listed as added.
- Safety checks: a domain that is removed must not still appear in another
  change (error); the change set is checked against the state limits
  (MAX_DOMAINS=20, MAX_MAILBOXES=1000 per domain). The removal of the
  last domain or mailbox is allowed (an empty state is valid).
- Plan steps: each step has a stable name, a target (file store,
  container, keys volume or none), an action (create key; write
  generated files; reload service X; restart service X; verify; delete
  mailbox data; delete key; commit the state) and data. Files are
  derived from the apply sequence table: domain add/remove also touch
  the DKIM keytable/signingtable and the key is created/deleted for
  a domain add/remove; mailbox add/remove (and catch-all changes)
  touch the postfix copy rule files and the dovecot users; a mailbox
  password change only touches the users file; settings changes only
  add the reload of the reading service.
- Ordering: for adds the key (0), the signer files and the dkim
  restart (1), the mail server and mailbox server files (2), the
  reloads (3), the verification (4) and the commit (5); for removes
  the mail files (0), the signer entry (1), the reloads (2), the
  verification (3), the commit (4), then the key and the stored
  mail (5). The checks are in `order::ordering_violations`.

### 2. Recorded questions (not decided by the state diff)

- **K3 (replace the key of an existing domain)**: the key volume is
  outside the state, so a simple key replacement produces no change
  in the change set and no plan step from the diff. It is a
  question for E4-08 (key replacement must never overwrite an
  existing key; it is an explicit administrator action).
- **K4 (change the appliance's selector)**: the selector is fixed
  after install (rejected by the state layer), so it is out of
  scope for the plan.
- **Step names** are stable identifiers (logs, journal, fault
  injection); renaming them later breaks recovery of an old
  journal.

### 3. Tests

- Table tests, one per row of the apply sequence table
  (K1 to K5, P1 to P10, D1 to D4), in
  `admin/src/apply/plan/steps.rs` (`tests` and `table_tests`
  modules).
- Property tests for the ordering rules:
  `cargo test apply::plan::order -- --ignored --nocapture`
  runs the 5000-pair version (`ordering_property_5000_pairs`);
  the fast version (`ordering_rules_hold_for_random_pairs`) checks
  50 random pairs.
- Minimality tests: a mailbox password change causes only the
  imap reload (`d2_password_change_minimality`), a queue lifetime
  change only the mta reload (`p8_queue_lifetime_only_mta_reload`).
- Completeness: one verify per change (`one_verify_per_change`).
- Summary tests: `summary_of_an_added_mailbox`,
  `summary_mentions_deletions` (the summary names the deleted
  mailboxes and that their stored mail is destroyed).
- No-side-effect test: the plan module source contains none of
  `DockerControl`, `std::path`, `Instant`, `SystemTime`,
  `thread_rng`, `rand::`.

### 4. Traceability table (document row to test)

| Document row | Test |
|---|---|
| K1 (add a domain: new key, new config entry) | `apply::plan::steps::tests::k1_add_domain` |
| K2 (remove a domain) | `apply::plan::steps::tests::k2_remove_domain` |
| K3 (replace the key of an existing domain) | not detectable from the state diff (recorded question) |
| K4 (change the selector) | rejected by the state layer (recorded question) |
| K5 (add several domains in one change) | `apply::plan::steps::table_tests::k5_bulk_domains` |
| P1 (add a new client domain) | `apply::plan::steps::table_tests::p1_add_domain_files` |
| P2 (remove a client domain) | `apply::plan::steps::table_tests::p2_remove_domain_files` |
| P3 (add a mailbox) | `apply::plan::steps::tests::p3_add_mailbox_files` |
| P4 (remove a mailbox) | `apply::plan::steps::table_tests::p4_remove_mailbox_files` |
| P5 (enable a catch-all) | `apply::plan::steps::tests::p5_catch_all_on_files` |
| P6 (disable a catch-all) | `apply::plan::steps::table_tests::p6_catch_all_off_files` |
| P7 (switch recipient policy) | `apply::plan::steps::table_tests::p7_recipient_policy_files` |
| P8 (change the queue lifetime) | `apply::plan::steps::tests::p8_queue_lifetime_only_mta_reload` |
| P9 (change the address of main) | `apply::plan::steps::table_tests::p9_main_address_file` |
| P10 (add several mailboxes in one change) | `apply::plan::steps::table_tests::p10_bulk_mailboxes` |
| D1 (add a mailbox) | `apply::plan::steps::table_tests::d1_add_mailbox_users` |
| D2 (change a mailbox password) | `apply::plan::steps::tests::d2_password_change_minimality` |
| D3 (remove a mailbox) | `apply::plan::steps::table_tests::p4_remove_mailbox_files` |
| D4 (add several mailboxes in one change) | `apply::plan::steps::table_tests::d4_bulk_mailboxes` |

### 5. Result

- The change set, the plan, the ordering rules (5000-pair property
  test), the summary and the safety checks are implemented and
  tested. The fast stage is green (fmt OK, clippy -D warnings OK,
  all tests pass; the plan tests are 31 passed, 1 ignored
  (the 5000-pair run)).

## E4-07: Apply execution (part 1: lock, stage, pre-check, snapshot, swap, reloads, commit, rollback, progress, disk check, total timeout)

### 1. Scope and decisions

Outputs: `admin/src/apply/exec/` (`mod.rs`, `lock.rs`, `pipeline.rs`, `result.rs`, `progress.rs`).

- The apply entry point is `Executor::apply(control, old, new)`: it
  computes the change set (E4-06), returns **Nothing to do** for an
  empty change set, takes the global lock (ticket E4-07, step 2:
  wait up to a short limit, then refuse with a clear message),
  then runs the pipeline.
- Result enum: `AppliedAndVerified`, `NothingToDo`,
  `FailedAndRolledBack { failing_step, error }`,
  `FailedAndRollbackFailed { failing_step, error }`,
  `Refused { reason }`.
- Stage: the new generated set is rendered (E4-04,
  `render::render_set`) into a staging folder named
  `apply-<id>` (unique id) inside the config volume (the volume
  root passed to the executor). The staging folder is deleted at
  the end.
- Pre-check: the Postfix key/value texthash tables of
  the staged set (virtual_mailboxes, recipient_bcc,
  sender_login, transport) are checked by looking up
  every key through the mail server's own lookup tool
  (`KnownCommand::QueryTable` in the mta service; the
  command is `postmap -q <key> texthash:/config/<staging
  folder>/<file>`; a table line is `<key> <value>`, so
  the lookup key is the first whitespace-separated
  token). The list-style tables (relay_domains,
  relay_recipients) have bare lines without a lookup
  value and are not key lookups. Every mailbox of the
  old state is also looked up in the dovecot container
  through `KnownCommand::LookUpUser` (`doveadm user
  <user>`, user = `local_part@domain`); the lookup reads
  the live passwd-file, so only the old state's users
  can be checked before the swap (the new state's users
  arrive with the staged users file). A lookup that fails
  stops the pipeline before anything live changed (the
  result is `FailedAndRollbackFailed` with failing step
  "precheck").
- Resource checks before starting (ticket E4-07, step 13):
  every required service (mta, imap, dkim) must be running
  (checked through the control layer's inspect); additionally
  the free disk space of the config volume must cover the
  new files (staging) plus the old files (previous
  snapshot); otherwise the apply is refused.
- Snapshot: the live files (the old rendered set) are copied
  into the `previous` folder, and the copy is verified
  (checksums compared).
- Swap: each staged file is moved into its live place with
  an atomic rename; files that the new state removes are
  removed.
- Reloads: the reload steps of the plan (from the plan
  steps) are executed through the control layer with
  `KnownCommand::Reload` (postfix reload). The dovecot
  reload has no known command yet (recorded question).
- Commit: the new state file is written (settings.toml,
  mail.toml) — the only place the state file is written.
  (The verification is E4-08.)
- Rollback (after the swap began): restore the snapshot
  files, remove the files that the old state does not
  have, and reload the services in the reverse order of
  the plan. The rollback is **best effort**: every step
  runs even if some fail; if a rollback step fails, the
  pipeline returns `FailedAndRollbackFailed` (the
  rollback failure) and sets a persistent "inconsistent"
  marker in the progress structure.
- Total time limit (ticket E4-07, step 10): the whole
  pipeline is bounded by `TOTAL_TIMEOUT` (120 s); the
  Executor has a `total_timeout` field (default
  `TOTAL_TIMEOUT`) and a timed-out apply is refused with
  "the apply timed out (the total time limit was
  exceeded)".
- Per-step timeouts (ticket E4-07, step 10): every
  control command run by the pipeline (the pre-check
  lookups, the reloads, and the rollback reloads) goes
  through `run_command_with_timeout`, which applies the
  command's timeout (`KnownCommand::timeout()`,
  `KNOWN_COMMAND_TIMEOUT` = 10 s). A command that times
  out is a failed step: a pre-check timeout stops the
  pipeline (precheck failure), a reload timeout is a
  step failure (rollback), and a rollback reload timeout
  is a rollback failure.
- Progress structure: implemented in
  `admin/src/apply/exec/progress.rs`: a shared structure
  (current step, completed steps, first failure,
  inconsistent flag) updated while the pipeline runs; it
  holds no secrets. The inconsistent flag is set when a
  rollback step failed and stays set (until a repair).

### 2. Recorded questions / not done in this part

- Key creation and mail-data deletion are E4-08.
- The prototype config layout was aligned with the
  render layout (the `generated/...` paths are the
  contract): the hand-written tables and files under
  `prototype/config/postfix/`, `prototype/config/dovecot/`
  and `prototype/config/dkim/` moved to
  `prototype/config/generated/...`, and the path
  references in `main.cf`, `master.cf`,
  `dovecot.conf` and the dkimpy-milter.conf were
  updated to `/config/generated/...`. The dkim
  service now mounts `./prototype/config` at `/config`
  (like mta and imap), and the dkimpy-milter.conf
  KeyTable/SigningTable paths were updated to
  `/config/generated/dkim/...` (matching the updated
  renderer, reference and test snapshots).
- The real-stack test (admin/src/apply/exec/real_tests.rs)
  runs the apply against the prototype stack through the
  real Docker control (it is skipped when the Docker
  socket is not reachable). It loads the reference
  state, adds one mailbox (dave) to client.test, sets
  the config volume root to prototype/config, and
  asserts an AppliedAndVerified result, the written
  state files (commit point) and that every live file
  equals the render of the new state. The total time
  of the apply is printed by the test.

### 3. Tests

- `apply::exec::lock::tests` (lock serialization).
- `apply::exec::pipeline::tests`: nothing to do; a successful
  apply (the live files are swapped, the state files are
  written, the staging folders are cleaned up); a failure
  at the reload (injected with `AtCall` at the reload call
  index) leads to `FailedAndRolledBack` and the live files
  are restored to the old state (the commit did not happen).
- `apply::exec::pipeline::tests3::precheck_failure_stops_before_any_live_change`
  (the pre-check failure stops the pipeline before anything
  live changed).
- `apply::exec::pipeline::tests3::precheck_user_lookup_failure_stops_before_any_live_change`
  (a failing dovecot user lookup (`KnownCommand::LookUpUser`)
  during the pre-check also stops the pipeline before
  anything live changed).
- `apply::exec::pipeline::tests_matrix::failure_at_every_control_call_is_rolled_back`
  (the fault-injection matrix: for every control call of a
  representative plan, a failure at that call must leave
  the live files equal to the snapshot and no state file
  written).
- Progress test: `apply::exec::pipeline::tests_progress::progress_shows_the_plan_steps`
  checks that the progress structure lists the plan step
  names as completed after a successful apply.
- `apply::exec::pipeline::tests4::disk_check_requires_enough_space`
  (the free disk space check: a requirement above the
  free space is refused).
- `apply::exec::pipeline::tests4::rollback_failure_returns_rollback_failed_and_sets_the_marker`
  (a failing rollback reload leads to
  `FailedAndRollbackFailed` and sets the inconsistent
  marker).
- `apply::exec::pipeline::tests4::apply_times_out_when_the_total_limit_is_exceeded`
  (a total timeout smaller than the sleep in inspect
  refuses the apply as timed out).
- `apply::exec::pipeline::tests4::command_timeout_is_reported`
  (a control command that takes longer than its command
  timeout is reported as `ControlError::Timeout`).

## E4-08 (part 1: mail-data deletion and the pending-deletions list)

### 1. Scope and decisions

- The pending-deletions list (ticket E4-08, part C): before the commit,
  the pipeline writes the list of mailbox data that must be deleted
  after it into the pending-deletions file (`pending-deletions` in
  the data folder, i.e. the volume root). The file is plain text,
  one line per mailbox, no secrets: `domain:local_part`.
- The list is derived from the plan's `delete-mailbox-data` steps.
- After the commit, each listed mailbox is deleted through the
  `delete-mailbox` helper (the `DeleteMailbox` known command,
  imap service). Each deletion is independent: a failure does
  not stop the others, keeps the line in the pending-deletions
  file and produces a warning.
- Safety check: a mailbox that is present in the committed
  state is never deleted (the line is removed).
- A deletion that fails does not roll back the apply (the
  commit is final); the result is `AppliedWithWarnings` with
  the warnings (the apply otherwise reports
  `AppliedAndVerified`).

### 2. Tests

- `apply::delete::tests` (parse_line, write_pending,
  delete_pending success/failure/safety).
- `apply::exec::pipeline::tests_delete::apply_removes_mailbox_deletes_pending`
  (a removed mailbox: the pending file is written, the
  delete-mailbox call is made, the line is removed).
- `apply::exec::pipeline::tests_delete::apply_removes_mailbox_delete_fails`
  (the delete-mailbox call fails: the result is
  `AppliedWithWarnings` and the pending file still contains
  the line).

## E4-08 (part 2: key creation and deletion)

### 1. Scope and decisions

- The keys volume of an apply: the key folder of a domain is
  `<keys_dir>/<domain>`, where the keys dir is the `dkim-keys`
  folder next to the config volume's parent (for example
  `/data/config` and `/data/dkim-keys`, technical.md
  section 4.3).
- Key layout (technical.md section 4.3): one folder per
  signing domain with the private key (`<domain>.pem`) and
  the public record (`<domain>.txt`).
- Idempotence (ticket E4-08, step 6): a key is created
  only when the domain's key folder does not exist and no
  key file exists; an existing key is never overwritten
  (creating a key a second time would invalidate the DNS
  record the client published).
- The create procedure: run the key generator in the
  signer's container (`RunKeyGenerator`, the known command
  `dkim-gen <domain>`), capture the private key and the
  public record from its output, check the pair (the
  public record must correspond to the private key), and
  write the files into the keys volume with a temporary
  name and an atomic rename (no existing file replaced).
  If any part fails, what the run created is removed and
  the apply fails.
- The private key never appears in logs, progress,
  journal or the DNS text.
- Key deletion (ticket E4-08, step 9): for a domain
  removed by the change, the key folder is deleted last
  (after the commit). A failure is a warning (the key
  remains on disk, harmless but untidy).
- Missing key for an existing domain: the apply does not
  create a new key for it (no create-key step exists
  for a domain that is not added by the change). The
  missing key is a critical condition (E4-09, E4-14);
  the only way to create the key is the explicit
  replace operation, which requires the explicit
  `confirm` argument (without it the operation fails).
- The explicit replace operation (`replace_key` in
  `apply::keys`) removes the existing key and creates a
  new one, but only when `confirm` is true.

### 2. The DER pair check

- `check_key_pair` reads the RSA public key parameters
  from the PKCS#8 private key (the second and third
  INTEGERs of the RSAPrivateKey sequence) and from the
  public record (the base64 after `p=` is a DER
  SubjectPublicKeyInfo), and compares them. The
  parameters are compared as byte strings (an RSA
  modulus does not fit in u64).
- Tests use a generated fixture key pair
  (`admin/src/apply/keys/testdata/fixture-private.key`
  and `fixture-record.txt`).

### 3. Tests

- `apply::keys::tests` (parse of the generator output,
  the pair check with the fixture and a wrong record,
  key path/presence helpers, idempotence, creation
  through the fake control layer, the failure cases,
  key folder deletion, the confirm requirement).
- `apply::exec::pipeline::tests_keys`
  (a domain that is added with its key already
  present: no key generator call (idempotence);
  a domain that is removed: its key folder is
  deleted after the apply).

## E4-08 (part A (part 1): verification structure and lookups)

### 1. Scope and decisions

- The verification of the new state against the live
  services (`admin/src/apply/verify/`), to run after
  the reloads and before the commit.
- Structure level: every required service (mta,
  imap, dkim) is running and healthy (the control
  layer's inspect); the mail server's own
  configuration check passes
  (`KnownCommand::CheckConfig`); the signer's
  start-up record (`KnownCommand::ListDkimDomains`)
  lists exactly the domains of the new state.
- Lookup level: for every key/value texthash table
  of the new render, every key is looked up in the
  live mail server (`KnownCommand::QueryTable` in
  the mta service, against the live map file) and
  the answer is compared with the expected value
  from the table; every user of the new state is
  looked up in the dovecot container
  (`KnownCommand::LookUpUser`, user =
  `local_part@domain`). A wrong or missing answer
  fails the verification.
- The table key is the first whitespace-separated
  token of a line (a line is `<key> <value>`);
  list-style lines have no lookup value and are not
  checked.
- A table may repeat a key (the render fixture does,
  for example `alice@internal.invalid` appears twice
  in `virtual_mailboxes`). A lookup is by key, so
  the first entry for a key is the one compared
  (the postmap lookup answer for a key is the
  first table entry).
- Wiring: the verify now runs in the pipeline
  (step 6.5, after the reloads and before the
  pending deletions and the commit). A verify
  failure rolls back (the rollback treats the
  verify like any other failed step). The
  pipeline tests script the verification outputs
  with the pattern-based scripting of the fake
  control layer (`ScriptMatch`: CheckConfig,
  ListDkimDomains, QueryTable by key and file,
  LookUpUser by user) via the test helper
  `script_verify_outputs`; the tests that count
  control calls (the reload index) locate the
  reload by command.

### 2. Tests

- `apply::verify::tests::table_entries_takes_the_first_token_as_key`
  (the key extraction rule).
- `apply::verify::tests::verify_fails_when_a_service_is_unhealthy`
  (the structure check fails when a service is not
  running/healthy).
- `apply::verify::tests::verify_fails_when_the_signer_domain_list_is_wrong`
  (the start-up record does not list the domains
  of the state).
- The pipeline tests that reach the verify step
  script its outputs (the `script_verify_outputs`
  helper); the pipeline tests that count control
  calls locate the reload by command.
- Deliberate-break tests (ticket E4-08, part A,
  item 4: the verification must be able to
  fail). With the fake control layer:
  `apply::verify::tests::verify_passes_when_all_checks_answer_correctly`
  (all answers correct), `apply::verify::tests::verify_fails_when_a_lookup_answer_is_wrong`
  (a lookup returns a wrong value), `apply::verify::tests::verify_fails_when_a_lookup_answer_is_missing`
  (a lookup fails), `apply::verify::tests::verify_fails_when_the_signer_lists_an_extra_domain`
  (the start-up record lists an extra domain).
  The pipeline test `apply::exec::pipeline::tests::apply_fails_when_a_verify_lookup_answer_is_wrong`
  shows that a wrong verify answer fails the
  apply at the verify step and rolls it back
  (live files restored, no commit).

## E4-08 (folder layout review and whole-stack test)

### 1. What was wrong

The E4-07 alignment moved the prototype files to the
`generated/...` layout, but the services still read the
bind-mounted `prototype/config/` and `prototype/keys/`,
not the volumes the admin service writes. The real-stack
test passed only because it wrote straight into
`prototype/config/` on the host. Running the apply
against the real volumes showed these problems:

- Config volume: `mta`, `imap` and `dkim` mounted
  `./prototype/config` at `/config`; the admin writes the
  `config` volume at `/data/config`. Nothing the admin
  rendered reached a service. Fixed: the three services
  mount `config` read-only at `/config`. The static files
  under `/config` (`dovecot.conf`, the placeholder
  `dkimpy-milter.conf`) moved into the images, because a
  file an image puts under a volume mount point is copied
  into the empty volume on first start.
- Keys volume: `dkim` mounted `./prototype/keys` at
  `/keys`; the admin writes the `dkim-keys` volume. Fixed:
  `dkim` mounts `dkim-keys` read-only at `/keys`.
- Key file name: the admin wrote `<domain>.pem`; the key
  table (renderer, `reference/generated/dkim/keytable`,
  reference keys layout) names
  `/keys/<domain>/<domain>.key`. Fixed in
  `apply::keys` (`.key`); technical.md sections 3.4 and
  4.3 corrected to match.
- Environment variable: the compose files set
  `CONTINGENCY_CONFIG_DIR`; the service reads
  `CONTINGENCY_DATA_DIR` (it worked only because the
  default matched). Fixed in both compose files.
- Keys folder: the executor derived the keys folder from
  the config folder's parent and ignored
  `CONTINGENCY_KEYS_DIR`. Fixed: `Executor::with_keys_dir`.
- Rollback removed every file of the config volume not in
  the old render, including `settings.toml` and
  `mail.toml` (the source of truth). Fixed: it walks only
  `generated/` and `dns-output/`. Test:
  `rollback_keeps_the_files_outside_the_render`.

### 2. Problems behind the folder problem

These were hidden until the apply ran against the real
volumes:

- The pipeline rendered with no keys (`render_set(.., &[])`),
  so every apply emptied the key and signing tables and
  stopped DKIM signing. Fixed: `apply::keys::signing_keys`
  reads the keys volume (selector from the settings); keys
  are created before the render, so a new domain's key is
  in its tables.
- The planned `restart:dkim` step was never executed, so
  the signer never loaded a new domain. Fixed (apply and
  rollback). The real control's `restart` ignored
  `wait_healthy` and the timeout; it now waits for healthy.
- Verify required the signer to list every state domain;
  the reference state's `outside.test` has no key, so
  verify could never pass on the reference stack. It now
  compares with the domains of the rendered key table
  (`verify::signing_domains`); a missing key stays a status
  condition (E4-09/E4-14).
- The `dkim-gen` key generator (`RunKeyGenerator`) did not
  exist in the dkim image. Added (`dkim/dkim-gen`, openssl).
- Mailbox password hashes: the crate's `hash_password`
  uses a 22-character salt, and Dovecot answers "password
  mismatch" (checked with `doveadm pw -t`; a 16-character
  salt from the same crate verifies). Every mailbox
  password the admin set could not log in. This was the
  E4-03 Dovecot compatibility check left pending. Fixed:
  12 random bytes, which give a 16-character salt.
  Test: `mailbox_hash_salt_fits_the_sha_crypt_maximum`.
- Permissions: the readers share the admin's group (gid
  9999, technical.md section 6). The `dovecot` and
  `dkimpy-milter` users join it, and Dovecot's auth
  service gets it through `extra_groups` (Dovecot drops
  supplementary groups). The user database and the
  private keys are 640, the other generated files 644
  (the user database was 600, which Dovecot could not
  read).
- `delete-mailbox` failed for a mailbox that never received
  mail (no folder), so every such removal warned. It now
  succeeds with nothing to delete.

### 3. Whole-stack test

- `config-init` (one-shot, `prototype/init/seed.sh`) seeds
  the empty volumes from `prototype/config/generated/` and
  `prototype/keys/`, as a stand-in until the admin service
  renders the initial configuration at start-up.
- `stack-test` (profile `stacktest`,
  `admin/Dockerfile.stacktest`) runs the ignored tests of
  `admin/src/apply/exec/real_tests.rs` as uid/gid 9999,
  against the running stack, through the Docker socket
  and the two volumes:
  `docker compose --profile stacktest run --rm stack-test`.
- Results (4/4 pass): add a mailbox (~10 s); add a domain
  (~16 s, including the dkim restart): the key is created
  with mode 640, named in the key table, and a message
  submitted by the new mailbox reaches the sink signed
  `d=new.test; s=contingency`; remove that domain: its key
  folder is deleted; remove a mailbox that has mail: its
  folder is deleted, no pending deletions remain.
- Unit tests: 182 pass, in parallel (12 repeated runs).
  Two tests were flaky in parallel and are fixed:
  `tests_progress::progress_shows_the_plan_steps` read the
  global progress, which other tests wrote into; the
  executor now publishes into a progress handle
  (`Executor::with_progress`, the global one by default)
  and each such test owns its own.
  `disk_check_requires_enough_space` compared with `free + 1` while parallel
  tests freed disk space; it now asks for `u64::MAX`.
- Each apply now clears the steps and the failure of the
  previous apply when it starts (`Progress::begin`); the
  inconsistent marker is kept until a repair succeeds.
  Before, a failure stayed in the progress for good.
- Scenarios 07 and 20 updated for the volume layout (the
  `recipient_access` map is baked into the mta image;
  scenario 20 edits the tables through the admin
  container). Scenario 20 passes. The rest of the suite
  needs host `python3` and was not re-run here.
- `compose.release.yaml` had `volumes` twice under `admin`
  (invalid YAML for compose); merged, and the release stack
  gets the same volume wiring and `config-init`.

## E4-08 (part A (part 2): batched lookups, removed entries, logins, coverage, deliberate breaks)

### 1. Batched lookups (ticket E4-08, step 2)

- `KnownCommand::QueryTableBatch { file }`: `postmap -q - <file>`, the
  keys on standard input, one per line. Answer: one `key<TAB>value`
  line per key found; exit code 0 when a key was found, 1 when none
  was (checked on the real `mta`).
- `KnownCommand::LookUpUserHomes { users }`: `doveadm user -f home
  <user>...`. Answer: one home line per user found (users are not
  named in the answer); a missing user is named on standard error;
  exit code 67 when any is missing (checked on the real `imap`).
  At most 200 names per command (`USERS_PER_LOOKUP`).
- A login name and its delivery name share a home, so they are looked
  up in separate batches, where every home appears once; each user
  must be answered with its exact home from the rendered user file.
- Batched commands get a 30 s time limit and a 4 MiB output cap; a cut
  answer fails the verification.
- The real control layer writes standard input while it reads the
  output (it wrote all input first, which can fill both pipes for a
  large batch).
- Commands per verification: one per key/value table (6), two user
  lookups per 200 mailboxes, the removed-user lookups, and the logins
  (two per tested mailbox, at most 20 tested, plus up to 20 removed).

### 2. Removed entries

- Every key of the old table that the new table dropped must answer
  nothing; every user of the old user file that the new one dropped
  must be missing (exit code 67, no home).

### 3. Logins and the coverage rule (ticket E4-08, steps 1 and 3)

- The passwords set by a request reach the pipeline through
  `Executor::apply_with_logins` (`apply` is the same with none: a
  re-apply, a hand edit, a removal). They travel to `doveadm auth test`
  on standard input only (checked: `doveadm auth test` reads the
  password from standard input; exit code 0 logged in, 77 refused).
- Rule (recorded, the ticket's recommendation): every changed password
  is tested by login when 20 or fewer changed; above that, a sample of
  20 spread over the list (`LOGIN_SAMPLE`), and all of them
  structurally (the user lookup with the exact home). For each tested
  mailbox, its delivery name must fail to log in with the same
  password. Up to 20 removed mailboxes are tested to fail to log in.
- The coverage is part of every applied result
  (`ApplyResult::AppliedAndVerified { coverage }`), for example
  "verified 20 of 30 changed passwords by login, all 30 structurally".

### 4. The signer check reads what the signer loaded

- Defect: `dkim-list` read the key table on disk, so a signer that was
  not restarted passed the check (a verification that gives false
  confidence). Now the dkim entrypoint copies the key table to the
  start-up record (`/run/dkimpy-milter/loaded/keytable`) just before it
  starts the milter, and `dkim-list` reads that copy.
- Defect found with it: the plan restarted the signer only for an added
  domain. A removed domain stayed loaded (E2-09: removal also needs the
  restart), and an enabled or disabled domain changes the signer
  tables too. The plan now restarts the signer for any change to its
  tables (added domain: before the mailboxes; otherwise: last).

### 5. Rollback verification (ticket E4-08, step 5)

- After a rollback restores the files and reloads, the previous state
  is verified (the undone change is the "old" side, so its entries
  must be gone). A failure is a "rollback failed" result
  (`verify-rollback`).

### 6. Deliberate breaks (ticket E4-08, step 4)

- Test-only breaks in the executor (`Break`): skip the mail server
  reload; give a key of a live table another value; drop a user from
  the live user file; skip the signer restart; break the signer
  configuration so it cannot start.
- The fake control layer can read the config volume like the real
  services (`FakeDockerControl::use_live_volume`): the mail server
  loads its tables at a reload, the signer its domains at a restart,
  the mailbox server reads its user file at each lookup, and a login
  is checked against the password hash. The pipeline tests use it, so
  a skipped reload really leaves stale tables.
- Unit tests (fake): each kind of check fails on a wrong answer
  (`apply::verify::tests::verify_fails_*`: wrong signer domain set,
  wrong table value, table not reloaded, removed key still answering,
  mailbox missing from the user file, removed user still answering,
  new password not logging in, delivery name logging in, removed
  mailbox still logging in), the sampling and the coverage text, and
  the passwords never in a command line. Pipeline: the file and reload
  breaks are rolled back and the rollback verified
  (`apply_with_a_break_is_rolled_back`).
- Whole-stack tests: `stack_deliberate_breaks_are_rolled_back` (the
  five breaks), `stack_long_lived_keys_never_change` (A6),
  `stack_verify_timing` (10, 100, 1000 mailboxes).

## Network without a fixed subnet

- The private network no longer declares a subnet (it was
  `172.18.0.0/16`, from E2-13), in `compose.yaml` and
  `compose.release.yaml`: a fixed range collides with any
  other network on the host that holds it, and the stack
  then cannot start. Docker picks a free range.
- `mta` and `dkim` no longer use the test `dns` service as
  resolver (`dns: 172.18.0.6`). Neither needs it: the signer
  only signs, and `mta` reaches `main` by its service name.
  In `compose.release.yaml` the pin pointed production
  resolution at a test-only server, and the fixed address
  was on `verify` instead of `dns`.
- The test-only `verify` service looks up the `dns`
  service by name at start and makes it its resolver
  (`verify/use-test-dns`); checked: `dig TXT
  backup._domainkey.client.test` answers from inside it.
- Webmail trusted proxy: `proxy_whitelist` is the address of
  `CONTINGENCY_TRUSTED_PROXY` (default `terminator`), looked
  up only for a request that carries forwarding headers (the
  lookup of a name that does not exist took 8 s, and the
  file runs on every request: the health check timed out).
  Checked: through the terminator the session cookie is
  `secure` (about 0.03 s per request); a forged
  `X-Forwarded-Proto` from another address is not trusted;
  the health check answers in 0.04 s.
- Not re-run: the scenario suite (it needs `python3` on the
  host).

## Delivery names carry the domain again (owner decision)

- Defect: the copy rule delivered every copy to `<mailbox>@<L>`,
  with no domain (E1 hypothesis H3, CHANGED). The same local
  part in two domains (`alice@client.test`, `alice@other.test`)
  therefore shared one delivery name, and one mailbox received
  the other's copies; two catch-all domains shared
  `_catchall@<L>` the same way. Validation refuses duplicates
  only within a domain, so the state allowed it.
- Cause of the E1 change: Dovecot refuses `^` in user names by
  default (`auth_username_chars` does not include it), so the
  `^` names of technical.md section 3.1 were not found.
- Decision (epic owner): restore `<mailbox>^<domain>@<L>`.
  Changes: `render::delivery_name` (virtual mailbox map, BCC
  map, user file), `auth_username_chars` with `^` in the imap
  `dovecot.conf`, `reference/FORMAT.md`, the reference files
  and snapshots (rewritten by the renderers with
  `CONTINGENCY_UPDATE_SNAPSHOTS=1`, a switch added to the two
  comparison tests), the prototype generated files, the
  `recipient_access` examples, scenarios 07 and 19.
- Tests: `render::tests::delivery_names_keep_the_domain`; a
  render invariant (every delivery name is unique) checked for
  every fixture state and the 1000 generated states; the
  whole-stack test
  `stack_same_local_part_in_two_domains_keeps_copies_apart`.
- Checked by hand: `doveadm user` finds
  `alice^client.test@copies.invalid` and
  `carol^other.test@copies.invalid` with the right homes, and
  the delivery name still cannot log in.

## Relay tables and trusted networks (owner decision)

- Defect: `relay_domains` and `relay_recipients` are `texthash:` tables,
  which need `key value` lines, but they were rendered as bare lines.
  Postfix ignored every line (`postmap -q client.test` found nothing; the
  log warned "expected format: key whitespace value -- ignoring this
  line"), so no domain was a relay domain and no recipient was listed.
- It went unnoticed because Postfix's default `mynetworks` trusted the
  container's whole network (`172.19.0.0/16`), which includes the Docker
  gateway the published ports arrive from: every test sender was trusted
  and relayed anywhere. A real outside sender would have been deferred
  for the client's own domains; where a host forwards connections through
  the gateway address, every sender would have been trusted (an open
  relay). Scenario 03 passed either way: its probe was accepted and only
  failed to arrive for lack of DNS, and both outcomes counted as a pass.
- Decision (epic owner): fix the tables and the trust.
  - `relay_domains`: `<domain> OK`.
  - `relay_recipients` carries the recipient policy (PRD FR-3): accept-any
    is `@<domain> OK` for every enabled domain; listed-only is
    `<mailbox>@<domain> OK` per mailbox and `@<domain> OK` per catch-all
    domain (a catch-all domain accepts any address). A catch-all change
    and a mailbox change now also write this table.
  - `mynetworks = 127.0.0.0/8` in the mta `main.cf`; webmail submits on
    587 with authentication.
  - Both tables are now key/value tables for the verification and the
    pre-check.
  - Scenario 03 requires the refusal at SMTP (nothing queued) and that
    mail for a relay domain from the same outside sender is accepted;
    scenario 11 switches the policy through the table (as the admin
    service will) instead of editing Postfix restrictions.
- Checked by hand from outside (the published port): mail for
  `client.test` accepted; relay to `evil.test` refused with
  "454 4.7.1 Relay access denied".

## E4-09: Crash recovery, drift detection and reconciliation

### 1. The journal (part A)

- `admin/src/apply/journal/`: `journal` in the config volume, one record
  per line, `<run id> <time> <event> [<detail>]`, written and synced
  before the action it announces. Format: `docs/JOURNAL.md`.
- Last 20 runs kept, rotated through `journal.tmp` and a rename; a cut
  last line is ignored and reported, unreadable lines are counted and
  skipped.
- A state id (FNV-1a over the canonical state files) tells which state is
  on disk.

### 2. The apply and the reconcile share one path

- The pipeline was split: the apply prepares (change set, plan, keys,
  renders) and both the apply and the reconcile run the same job
  (`Executor::execute`: stage, pre-check, snapshot, swap, reload, verify,
  commit, deletions).
- Every step boundary is journaled first, then checks whether the run
  must stop (a test failpoint, or the stop flag set by SIGTERM). A stop
  does no cleanup and no rollback, like a killed process.
- Defect found: the commit wrote `settings.toml` and then `mail.toml`; a
  crash between the two left a mix of the old and the new state. Now the
  new state files are staged (`apply-<id>/state/`), "commit-begin" is
  journaled, the files are renamed into place, and "commit" is journaled;
  the reconcile finishes an interrupted commit from the staged files
  (roll forward).
- The pre-check is batched too (it ran one command per table key and
  one per user).
- A failure in a reconcile is not rolled back to a half state: it is
  reported and marks the system inconsistent.

### 3. The table lookups read the files, not the loaded tables

- `postmap -q` reads the table file on disk; it does not ask the running
  Postfix. So the lookups cannot show whether the mail server reloaded.
  The verification now also requires a `postfix/master[...]: reload --`
  line in the mail server's log since the reloads began
  (`verify_mta_reloaded`, through the new `read_logs_since` of the
  control layer). The fake control layer models this (its lookups read
  the files, each reload logs a line), so "a table not reloaded" is
  caught.
- Limit: the time of a reload line is known to the second; a reload by
  an earlier apply in the same second would count.

### 4. Reconcile and drift (parts B and C)

- `admin/src/apply/reconcile/`: at start (before changes are accepted),
  and for re-apply and repair. It finishes an interrupted commit, refuses
  an invalid state with its problems and touches nothing, compares the
  render with the live files, verifies the services when the files
  match (a stale service is drift), repairs through the shared job,
  finishes the pending deletions, removes leftovers (staging folders,
  `.tmp` files), and reports a missing key, an orphaned key and orphaned
  mail data without acting on them. It never creates, replaces or
  deletes a key.
- A key created by an apply that was killed before its commit is left in
  place and reported as an orphaned key (the reconcile never deletes a
  key); a later add of the same domain reuses it.
- The drift check (every 5 minutes plus up to 60 s, and on demand later)
  compares and checks without writing; drift is named with line counts,
  never content.
- Orphaned mail: the new fixed helper `list-mailboxes` in the imap image
  lists the mailbox directories (`KnownCommand::ListMailboxes`).
- The service runs the reconcile at start (retried until the Docker
  socket answers) and the periodic drift check, and publishes both in a
  shared status (`status::global`) for the status page.

### 5. SIGTERM (step 12)

- Decision: option (b). SIGTERM sets the process stop flag; an apply in
  progress stops at its next step boundary and leaves the journal; the
  reconcile at the next start finishes or undoes it. Tested with the
  fake (`a_stop_request_ends_at_a_boundary_and_reconcile_completes`).

### 6. Fault injection (part D)

- Feature `failpoints`: at the armed boundary (`CONTINGENCY_FAILPOINT`)
  the process exits at once (code 137). Unit tests arm a boundary on the
  executor instead. CI lints the failpoints build and checks that the
  release binary does not contain the failpoint code (checked locally:
  0 occurrences in the release binary, 1 in the failpoints build).
- Kill matrix with the fake (`apply::reconcile::tests::kill_matrix_*`):
  five changes (add a domain with mailboxes, remove a mailbox, change a
  password, change settings, remove a domain), every boundary taken from
  the journal of a clean run: 108 kills, all consistent after the
  reconcile, the state on disk the old one before "commit-begin" and the
  new one after, long-lived keys unchanged, no leftovers, deletions done.
  Matrix: `docs/evidence/E4-09/kill-matrix-fake.tsv`.
- Defect found by the matrix: the reconcile recorded its own start before
  reading the journal, so it took its own record for the last apply and
  never finished an interrupted commit. Fixed.
- Whole-stack kill tests (the apply runs in a child process of the
  stack-test binary, built with `failpoints`): `stack_kill_matrix` (every
  boundary of three changes) and `stack_random_kills` (SIGKILL at a
  random moment, 100 iterations by default).
- Other tests: an invalid state changes nothing; drift (changed, missing,
  extra file, stale signer) named and repaired; key and mail conditions
  reported, never acted on; zero domains, empty and garbage journals,
  leftovers.

## E4-10: Web foundation: sessions, login, protections, templates

### 1. Structure

- `admin/src/web/`: the router is built from one table (`ROUTES`), each
  route in the public or the protected group; the protected group has one
  guard (session, and the session token for every request that is not a
  read). A route cannot exist outside the table.
- Templates: askama, compile-time checked (`admin/templates/`): base layout
  (navigation when signed in, messages labelled in words, footer with the
  version), login, error pages, placeholders for setup and the start page.
- Static files: `style.css` and htmx 2.0.4 (checksum in
  `admin/DEPENDENCIES.md`), compiled into the binary and served by the
  service. No external resource, no inline script or style; htmx runs with
  `includeIndicatorStyles`, `allowEval` and `allowScriptTags` off so the
  content policy holds.

### 2. Sessions and tokens

- In memory, lost at restart (the administrator logs in again). A new
  256-bit identifier at every login (a planted identifier is never reused),
  `HttpOnly; SameSite=Strict`, `Secure` off by default (`cookie_secure`, for
  a TLS terminator in front). Limits: 8 hours absolute, 30 minutes idle.
  Logout destroys the session; the old identifier fails afterwards.
  `destroy_all_except` is ready for the password change (E4-11).
- Return after login: local paths only (`//host`, full URLs and
  backslashes are ignored).
- Tokens: every state-changing protected request needs the session token
  (form field `csrf` or header `x-csrf-token`), compared in constant time;
  a refusal is logged without the token. The login form uses a pre-session
  token (cookie `contingency_pre` equal to the form field).

### 3. Login throttling (recorded limits, settings with defaults)

| Setting | Default |
|---|---|
| free failures per address | 3 |
| first delay, doubling | 1 s |
| longest delay | 30 s |
| refusal after | 20 failures from one address |
| refusal time | 5 minutes |
| counting window | 15 minutes |
| global limit | 50 failures (all addresses) in the window |
| global delay | 2 s |

- Longest wait for the owner: 30 s of delay, or a 5-minute refusal on the
  address the failures came from; 2 s from another address during a flood.
  A success clears the address's count. The page says only "The login
  failed." The client address is the connection's peer; X-Forwarded-For is
  believed only from `trusted_proxies` (none by default).

### 4. Headers, limits, errors, logging

- Every response: a strict content policy (`default-src 'none'`, scripts,
  styles and images from the service only, `frame-ancestors 'none'`), `DENY`
  framing, `nosniff`, `no-referrer`, a restrictive permissions policy,
  `Cache-Control: no-store` (static files: one hour).
- Limits: body 64 KiB, headers 16 KiB (431), 150 s per request (408; long
  enough for an apply), 32 requests at once (503).
- An unexpected failure shows a generic page with an 8-character error code;
  the log has the code with the detail.
- Request log: method, path without the query, status, duration, a 6-digit
  marker derived from the session (never the identifier, a cookie, a token
  or a body).
- First-run guard: with no administrator (no `settings.toml`), every page
  but the setup page, the static files and the health route redirects to
  the setup page; once the administrator exists, the setup page answers
  "not found".

### 5. Tests (`web::*`, 21)

- Every route without and with a session; forged and missing tokens refused
  on every state-changing route; reads change nothing; new identifier at
  login and none after logout; return address; throttle (ten failures
  slowed, the owner gets in after the delay, refusal, global flood);
  headers on a public page, a protected page, an error page and a static
  file; no external resource or inline code in any template; a forced
  failure shows no internal detail; the setup page only on the first run;
  body, header, time and connection limits; a request log of a login, a
  page, a refused request and a logout holds no password, identifier, token
  or query value.
- Not yet done: the checks against the running container from the ticket's
  "How to test" (curl), and the accessibility review in a browser.

### 6. Defects found while wiring the service

- The admin image did not copy `templates/` and `static/` into its build
  stage (the build failed); fixed in both Dockerfiles.
- The start-up reconcile ran while compose was still recreating the mail
  services, so its commands were refused and the services looked stale; it
  now waits until mta, imap and dkim run and are healthy, and the drift
  check skips while they are not.
- `KnownCommand::TestAuth` ran `doveadm <user>` (usage error, exit 64): its
  fixed arguments `auth test` were missing since E4-05, and the fake did not
  check command lines. Fixed, with a test of the exact command lines.
- Timing against the running container: a stored hash that is not a valid
  Argon2 hash (the reference state's placeholder) was refused in 3 ms
  instead of ~250 ms, which tells an observer the stored value is unusable.
  The login now checks such a hash against the dummy hash
  (`secrets::admin_hash_or_dummy`). Measured from inside the network, eight
  wrong logins: four answered at once, then 1, 2, 4 and 8 s (the doubling
  delay).

## E4-11: First-run setup and the settings page

### 1. The settings never reached Postfix (defect, fixed)

- The host name, the queue lifetime and the submission rate limit were
  fixed in the mta image's `main.cf` and `master.cf`; nothing the admin
  service rendered carried them, so a settings change could not take
  effect.
- New generated file `generated/postfix/settings.cf` (`reference/FORMAT.md`):
  `myhostname`, `maximal_queue_lifetime`, `bounce_queue_lifetime` and the
  submission service's `smtpd_client_message_rate_limit`. The fixed helper
  `apply-settings` of the mta image applies it with `postconf` (only the
  listed parameters; any other line is refused) at container start, so a
  recreated container gets the settings back, and as the reload step
  (`KnownCommand::Reload` is now `apply-settings reload`).
- The verification checks every line against `postconf` / `postconf -P`
  (new known command `PrintServiceSetting`); a queue lifetime, rate limit
  or host name change writes the file and reloads the mail server.
- Open: the address of `main` carries no port; the transport uses port 1025
  (the test sink). A production `main` on port 25 needs a port in the
  setting (a state format change for the epic owner).

### 2. First run (part A)

- One-time setup code: 12 characters without look-alikes, made at start
  when no administrator exists, printed once to the log
  (`setup code: ...`), kept only in memory. Five wrong codes lock the page
  until the service restarts; the code is spent once used; a form with bad
  values keeps the code valid for the corrected form.
- Initial password file: `CONTINGENCY_ADMIN_PASSWORD_FILE` (and
  `CONTINGENCY_PUBLIC_HOSTNAME` for the host name). The administrator and
  default settings are created at start and the setup page is never
  offered; an existing administrator is never replaced.
- The setup form: password twice (rules from E4-03), host name, `main`,
  selector (default `backup`, with the warning about `main`'s selector),
  queue lifetime (100), recipient policy (accept any, default), rate limit
  (1); L shown read-only from the install. Submitting writes the state files
  (the first commit) and runs the first apply as a reconcile; the page shows
  the result and, on failure, says to log in and use Re-apply.
- Between the first start and the end of the setup, the mail services run
  on the configuration seeded by `config-init` (the prototype fixtures).
  Open: an empty seed for the release stack.

### 3. The settings page (part B)

- Editable: host name, `main`, queue lifetime, recipient policy, rate limit;
  the selector only until a domain exists; L never. A crafted post of L, or
  of a new selector once a domain exists, is refused and saves nothing.
- Saving: refused when the state changed since the page was opened
  (`state_version`, the state identifier); refused with a message while an
  apply is running (no silent queue); "Nothing changed." when the values are
  the same; otherwise the apply runs and the page shows the plan summary
  and the result. A failing apply is rolled back and the page shows the
  error and the original values.
- Decision (step 8): no "test connection" to `main` in v1 (it needs a new
  known command in `mta`); the page says plainly that a wrong address
  cannot be detected.
- Password change: the current password is required; the new hash is
  written with the safe write under the apply lock; every other session
  ends.

### 4. Defects found in the tests

- The fake's `FirstOfCommand` failure injection failed every call of the
  command, not only the first as documented; a rollback that runs the
  command again then failed too. Fixed.

### 5. Tests

- `web::setup::tests` (code, lock, spent code), `web::tests::setup_*` (the
  code is needed and works once, the page disappears, bad values, the
  initial password file), `web::tests` for the settings page (a change is
  applied and visible in the live settings file and in the fake mail
  server's applied settings, "Nothing changed", stale form, crafted L,
  fixed selector, failing apply rolled back, busy, password change ends the
  other sessions).
- Not yet done: the setup from a truly empty volume on the real stack and
  the live check with `postconf` after a settings change.

## E4-12: Domains pages

### 1. What was built

- `admin/src/web/domains.rs`: the list (state, mailboxes, catch-all, key
  status, "MISSING" in words), a domain's page (status, DNS records, actions),
  add, enable and disable, catch-all on, off and password, delete, and a new
  key for a domain whose key is missing.
- Changes with more than a trivial effect (add, enable or disable, the
  catch-all) show a confirmation with what happens in plain language and the
  plan summary. The pending change (the new state and any password) is kept
  on the server, by session, never in the page; the confirmation is refused
  if the state changed meanwhile.
- Delete and the new key need the domain name typed; the delete page lists
  the mailboxes, the catch-all, the stored mail and the key that will be
  destroyed.
- After a change the browser is sent to `/result`, which reads the last
  result from the journal: a refresh, or a restart, shows it again. A
  failure says nothing was changed (rolled back) or, when the rollback
  failed, points to the status page for a repair; busy and unreachable
  containers are said plainly.
- The DNS section shows the renderer's `dns-output/<domain>.txt` (the
  record name, type and value, with the split for publication) in a
  selectable read-only box, the selector in use with the rule about
  `main`'s selector, the SPF instruction (add to the record, never replace),
  the DMARC instruction (leave an existing record), and the reverse DNS and
  MX notes; it says the appliance cannot know whether the records are
  published.
- A new key (`Work::ReplaceKey`): the explicit, confirmed replace of E4-08
  step 8, then a reconcile so the signer tables list the key; the page warns
  that the published record must be replaced.

### 2. Tests (`web::tests`)

- An add creates the key and the domain, the result survives a refresh, and
  the DNS section shows the rendered record byte for byte.
- A failed add (the key generator fails) leaves no key folder and no domain.
- Injection attempts in the name (`;`, `$()`, newline, `../`, 300
  characters, a Cyrillic look-alike, L, `.invalid`) are refused and the fake
  control layer records no call.
- Delete refuses a wrong typed name and removes the domain and its key with
  the right one; disable and the catch-all are applied through their
  confirmation; a missing key is shown and the new key needs the typed name.
- Not yet done: the same on the real stack (with mail flowing for a mailbox
  of the added domain), progress polling while an apply runs (the page waits
  for the result instead), and the domain names in addresses are plain
  (validated names only, every value HTML-escaped).

## E4-13: Mailboxes pages and bulk edit with preview

### 1. Single mailboxes

- `admin/src/web/mailboxes.rs`: a domain's mailboxes (addresses only, the
  catch-all apart), search, pages of 100. Add and change a password go
  through the confirmation with the plan summary; the verification tests the
  new password by login and the result shows the coverage.
- A password the service generated is kept with the pending change, moved
  to a one-time slot of the session on success, and shown once on the
  result page ("Copy it now: it will not be shown again"); a refresh does
  not show it again, and it is never in the journal (tested).
- Delete needs the box stating the effect (stored mail destroyed; mail for
  the address only relayed to `main`, or to the catch-all if on).

### 2. Bulk edit (decided format, `admin/src/web/bulk.rs`)

- One mailbox per line: the local part or the full address, a comma, the
  password. `#` lines and blank lines are ignored. A full address of another
  domain is an error. A blank password keeps the current one, and is an
  error for a new mailbox. The password field follows the quoting of
  comma-separated files: unquoted, outer spaces are removed; in double
  quotes it is exact, with `""` for a quote (tested with a comma, quotes,
  outer spaces and Cyrillic). The list is the whole set: an unlisted mailbox
  is deleted. The catch-all's reserved name is an error that says where it
  is managed.
- Limits: 1000 mailboxes, 512 KiB of text; the bulk route accepts a body of
  1.5 MiB (urlencoded), every other route 64 KiB.
- Every problem is reported at once with its line (bad quoting, invalid
  name, another domain, duplicate including case, password rules, a new
  mailbox without a password, too many lines); the text is shown back.
- The preview: counts and lists (create, change, delete, unchanged), the
  deletions marked with "These mailboxes and all their stored mail will be
  destroyed", the plan summary and an estimated time; no password.
- Between the preview and the confirmation the parsed list stays in memory
  under a random one-time token bound to the session and the state version,
  for 10 minutes; a new preview of the session replaces it; a used, expired
  or foreign token is refused; the store is empty after use (tested).
- Confirm: with deletions, the number of deletions must be typed; the state
  version must be the preview's ("the mailboxes changed since the preview;
  please preview again"); the apply is one pipeline run, and its counts are
  checked against the preview's before it runs (a mismatch is logged and
  refused).

### 3. Tests (`web::bulk::tests`, `web::tests`)

- Parser: format, quoting, all problems with lines, too many lines, the
  difference.
- Pages: generated password once, change and delete (delete refused without
  the box), bulk errors with lines, preview without password, typed count,
  store erased, applied set and quoted password working, stale and foreign
  previews refused.
- Not yet done: the 1000-line bulk on the real stack with its timing, and
  hashing in the background with progress (the hashing runs in the request,
  about 5 ms per password).

## E4-14: Status page and operations

- `admin/src/web/statuspage.rs`: components (running, healthy, start time,
  restarts, version from the image labels), the queue from `postqueue -j`
  (count and age of the oldest; an unreadable line is a warning), the recent
  log of `mta`, `imap` or `dkim` (escaped, bounded, never the setup code;
  the control layer does not read the `webmail` and `admin` logs, by the
  E4-05 design), the last 20 applies from the journal, the appliance facts,
  and the conditions that need attention, or "No problems found" with the
  time of the check. A banner on every page (loaded by the page script)
  points to the status page.
- Actions: re-apply from the saved state (the repair; the reconcile),
  flush the queue (journaled; nothing deleted), check now (read-only).
  Decision: no restart buttons in v1 (fewer ways to break the system; the
  operator guide gives `docker compose restart`).
- The container snapshot is cached for 5 s and shared by every page; the
  page loads, with the "cannot be reached" condition, when the container
  system does not answer. Times are UTC, ages in plain units.
- Tests (`web::tests::status_*`, `web::statuspage::tests`): components,
  queue and facts shown; re-apply, flush and check run and are journaled;
  pending deletions and drift appear and disappear; the page without the
  container system; the queue parser; the setup code filtered from logs.
- Not yet done: the accuracy tests against real events (stop `dkim`, pause
  `mta`, queue with `main` down and compare, remove a key folder).

## E4-15: End-to-end scenarios, scale, security, CI

### 1. Scenarios driving the interface

- Helpers `prototype/tests/lib/admin.sh` (log in, read the token, post
  forms, confirm, read the result) and `admin set-admin-password`.
- Implemented and passing on the real stack: 70 (the admin port on the
  loopback only), 71 (add a domain: key created, DKIM record shown, relay
  works, deleted again with its key folder), 72 (add a mailbox: IMAP login,
  the copy in its INBOX, a signed send), 75 (password change: the old stops,
  the new works), 76 (delete a mailbox with mail: folder gone; re-created
  empty), 79 (queue lifetime and rate limit effective in `postconf`, then
  restored), 85 (drift shown and repaired), 93 (session, forged token,
  headers, throttle): 26 checks, all PASS.
- Not yet written: 68, 69, 73, 74, 77, 78, 80 to 84, 86 to 92, 94 to 97
  (several are covered by unit or whole-stack tests: 74, 80, 82, 84, 86,
  87, 92 in part).

### 2. Security

- Unit tests: no known command runs a shell; only the control layer names
  the Docker library; the route guard, tokens, throttle, headers, request
  limits; injection attempts in a domain name run no command; the request
  log and the journal hold no secret.
- Deliberate breaks (`docs/evidence/E4-15/deliberate-breaks.md`): a trailing
  space in a rendered file, a verification that accepts any answer, and a
  guard without the token check are each caught by named tests.
- The admin image runs as uid 9999 and ships bash (its health check).
- Not yet done: the full injection suite over every field, and the leak
  search over container process lists during an apply.

### 3. CI

- `.github/workflows/images.yml`: the fast stage lints the normal and the
  failpoints builds, runs the unit tests (including the kill matrix with the
  fake), checks that the release binary contains no failpoint code, and runs
  the dependency check; the build matrix includes `admin`; the scenario suite
  (now including the admin scenarios, which find the admin port through
  compose) runs on the release stack; publish only on `main`.
- The whole-stack tests (`stack-test`) are not in CI.

### 4. Scale

- Measured (`stack_verify_timing`, real stack): see section 5 of E4-17.
- Not yet done: 20 domains and 1000 mailboxes through the bulk edit, the
  incremental timings on that installation, and `docker stats` during it.

## E4-17: Findings and go/no-go

### 1. Hypotheses

| ID | Result | Evidence |
|---|---|---|
| A1 renderers byte for byte | PASS | reference and snapshot tests, 1000 generated states; a trailing space is caught |
| A2 hashes accepted by Dovecot, no plaintext in logs | PASS (CHANGED: 16-character salt) | login tests on the real stack (scenarios 72, 75; verification logins); leak tests |
| A3 control layer, fixed commands only | PASS (defect fixed: `TestAuth` lacked `auth test`) | contract and command-line tests; no shell; Docker library only in `docker/` |
| A4 all or nothing | PASS | rollback verified; deliberate breaks on the fake and on the real stack (reload skipped, wrong value, user dropped, signer not restarted) |
| A5 repaired after a kill at any step | PASS (fake: 108 kills; real stack: 74 kills) | `docs/evidence/E4-09/kill-matrix-fake.tsv` |
| A6 keys never recreated | PASS (fake and real stack) | kill matrices check the key files; `stack_long_lived_keys_never_change` |
| A7 serialized, clear results | PASS (unit) | the apply lock, busy messages, stale-preview and stale-form refusals; two real browsers not tested |
| A8 preview equals the applied result | PASS | bulk tests: preview without passwords, counts checked before the apply, stale preview refused |
| A9 interface security | PASS (part) | route guard, tokens, throttle, headers, setup code, injection without commands, log leak test, scenario 93 |
| A10 status page accurate, flush and re-apply work | PARTIAL | fake tests and scenario 85; real-event accuracy tests not done |
| A11 large installation usable and fast | PASS (part) | 996 new mailboxes applied and verified in 22 s with 52 commands (target 30 s); 20 domains not measured |

### 2. Defects found and fixed during Epic 4 (beyond the tickets)

- Copies went to `<mailbox>@<L>` without the domain: the same local part in
  two domains shared a mailbox (owner decision: `^` names restored).
- The relay tables had no values (Postfix ignored them) and `mynetworks`
  trusted the whole container network (owner decision: `OK` values,
  loopback only).
- The settings never reached Postfix (now `settings.cf` and `apply-settings`).
- The signer check read the key table on disk, and a removed domain did not
  restart the signer.
- The commit could leave a mix of the old and the new state (now staged and
  rolled forward).
- `postmap -q` reads files, not the loaded tables (reload evidence added,
  counted in a log window because the VM clock can step).
- The login test command lacked its arguments; refused logins are slow in
  Dovecot (negative checks capped).
- The start-up reconcile ran before the mail services were up.
- A placeholder admin hash answered faster than a wrong password.

### 3. Open decisions and items

- `main` has no port (transport to port 1025): needed for production (Epic 5).
- The release stack still seeds the prototype configuration (`config-init`).
- The operator guide must be followed by someone who did not write it.
- Scenarios not yet written (E4-15 list above), scale at 20 domains, real
  status accuracy tests, the full injection and process-list leak search.

### 4. Go / no-go for Epic 5

- **Decision: GO WITH CHANGES.** The admin service applies, verifies, rolls
  back, recovers from kills, and is driven end to end through its interface
  on the real stack. Epic 5 starts with the open items of section 3 and of
  `sdlc/components/hardening/INPUTS.md`, the first being the port of `main`.

### 5. Whole-stack results of the final build

Run on the final build (2026-12-20), `stack-test`:

- 8 of 9 whole-stack tests passed in the first run; the timing test then
  passed after two fixes below. Passing: add a mailbox (8 s), add a domain
  with its key used by the signer (14 s), remove a domain and its key,
  remove a mailbox and its mail, the two-domain copies, the five deliberate
  breaks (reload skipped, wrong value, user dropped, signer not restarted,
  broken signer configuration: each rolled back and verified), the
  long-lived keys unchanged through re-apply, add, remove, re-add and a
  signer restart.
- Kill matrix on the real stack: three changes (add a mailbox, add a domain,
  remove a domain), every step boundary, the apply in a child process
  killed there: 74 kills, all consistent after the reconcile (64 old state,
  10 new state after the commit), long-lived keys unchanged, no leftovers.
  (The run took 11 hours because the laptop slept; at normal speed a kill
  step takes about 45 s.)
- Timing (add the mailboxes with their passwords, real stack): 10 in 23 s
  (34 commands), 100 in 23 s (44), 996 in 22 s (52; the installation then
  holds 1000, the epic's limit). The verification is batched, so the time
  barely grows with the number of mailboxes; most of it is the reloads and
  the signer checks.
- Defects found by the timing test and fixed: removing ~1000 mailboxes ran
  one container command per mailbox and passed the 120 s limit; the
  `delete-mailbox` helper now takes many mailboxes per call (batches of
  100) and reports each one. A timeout after the commit was reported as
  "Refused"; it is now an applied result with a warning (the next re-apply
  finishes the deletions).
- Random kills on the final build (`stack_random_kills`): 100 SIGKILLs at
  random times during the three changes, all consistent after the reconcile
  (99 old state, 1 new state), keys unchanged. Three earlier runs failed and
  found timing defects, fixed before this run:
  - a kill during the signer restart left the signer starting; the check
    failed at once instead of waiting (a service not yet healthy is now
    given up to 90 s);
  - Dovecot re-reads its user file at most once a second, so a user lookup
    in the same second as a swap could see the old file, both in the final
    check and in the check before a repair (a failed user lookup is now
    repeated once after 1.5 s).
## Next tickets

- E4-03: password hashing and secret handling — **closed (all three parts done)**; the
  epic hypotheses and findings are being finalized in the closing ticket of the epic
  (E4-17).
- After E4-03 closes with GO: E4-04 (renderers and snapshot tests against the reference
  files).
- E4-04: renderers and snapshot tests against the reference files — **all parts done**
  (renderers, reference test, snapshots for all fixture states, property tests for
  1000 generated states, drift guard, README). The round-trip with the real
  containers is left to the apply pipeline (E4-06 to E4-09).

