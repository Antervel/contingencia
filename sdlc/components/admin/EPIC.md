# EPIC 4: Admin service and interface (`admin` container)

**Project:** Contingency Mail Appliance
**Epic ID:** E4
**Status:** Blocked until Epic 3 closes with GO (or GO WITH CHANGES)
**Source documents:** `contingency-appliance-PRD.md` (FR-1 to FR-14, FR-18 to FR-23, IR-7), `technical.md` (section 4 and sections 6, 7), `epic-4-admin/INPUTS.md` (created at the end of Epic 3), and the findings of Epics 1 to 3

---

## 1. Why this epic exists

The first three epics proved, by hand, that the mail system works: copies are made, mailboxes have two names, outgoing mail is signed, webmail is locked down. All of it was configured with **files written by a person**. A product the client's staff can run needs the opposite: an administrator opens a web page, adds a domain and a list of mailboxes, and the system **writes those files, applies them to the running containers, checks that they work, and undoes the change if they do not.**

That is this epic. The `admin` service is the only piece of code we write ourselves, and it is the part of the product that carries the most responsibility:

- It owns **all configuration state**, in plain text files that a human can read, back up and, in an emergency, edit.
- It **generates** every file the other containers need. The earlier epics produced a **reference** for each (`reference/generated/`, `FORMAT.md`), and the service's output must match it **character for character**.
- It holds the **Docker socket** (PRD IR-7), so it can run commands in the other containers, restart them and read their logs. It is therefore the most powerful component in the stack, and its own security matters more than any other.
- It **verifies every change** in the running system and **rolls back** on failure (PRD FR-13a). A bad change must never leave the backup server half-configured at the moment `main` is down and people depend on it.
- It holds the **private signing keys' lifecycle**: creating a key once per domain and never recreating it by accident (Epic 2).

The build order follows `technical.md` and the dependency between the layers. Each layer is tested before the next one is built on it:

1. **Core without Docker:** the state model and validation, password hashing, and the renderers, tested against the reference files with snapshot tests.
2. **The Docker control layer:** exec, restart, health and logs, behind an interface that tests can replace with a fake.
3. **The apply pipeline:** planning, execution, verification, rollback, crash recovery.
4. **The web interface:** login, settings, domains, mailboxes, bulk edit, status.
5. **Integration:** end-to-end scenarios against the real stack, scale tests, CI, documentation.

## 2. Prerequisites

- Epic 3 is closed with the tag `e3-complete` and a GO or GO WITH CHANGES decision in `epic-3-webmail/docs/FINDINGS-E3.md`.
- `epic-4-admin/INPUTS.md` exists. It is the single index of everything this epic needs from earlier work, created by ticket E3-13. If it is missing or incomplete, stop and ask.
- The following documents are final and read by everyone working on this epic:
  - `reference/FORMAT.md` and the folders `reference/state/`, `reference/generated/`, `reference/dns-output/`, `reference/keys-layout/` and `reference/static/`;
  - the apply sequence tables for `mta`, `imap` and `dkim` (from E1-09, E1-10, E2-09 and E2-11), including the **ordering rules**;
  - the verification commands recorded in the findings of Epics 1 to 3;
  - the key rules from Epic 2: a key is created **once**, and re-applying must never recreate it.
- The whole scenario suite (scenarios 01 to 67) passes, and the pipeline publishes `mta`, `imap` and `dkim`.
- The stack runs with the files hand-written in `prototype/config/`. Epic 4 replaces the hand-writing, not the files' formats.

## 3. Scope

### In scope

- The Rust `admin` service and its container image, built and published by the pipeline like the other images.
- The **state files** (`settings.toml`, `mail.toml`), their model, validation and safe writing, including hand-edited files.
- **Password hashing** for mailboxes and for the administrator, and the handling of plaintext passwords in memory.
- The **renderers** for every generated file and displayed text, byte-identical to the reference files.
- The **Docker control layer** and its fake for tests.
- The **apply pipeline**: planning, ordered execution across containers, verification, rollback, mail-data deletion after success, key creation, crash recovery and reconciliation, and serialization of concurrent changes.
- The **web interface**: first-run setup, login, settings, domains, mailboxes, bulk edit with preview, status page, queue flush, and re-apply.
- Security of the service itself: authentication, sessions, CSRF protection, login throttling, security headers, secret handling in logs and pages, and strict control of what it may execute through the Docker socket.
- Automated scenarios (from number 68), scale tests, and the extended CI pipeline.
- An operator guide for the administrator.

### Out of scope

- Multiple administrator accounts, roles, and audit logs (PRD non-goals). A small history of the last apply results is kept for recovery and display, but it is not an audit log.
- HTTPS for the admin interface (it is internal and plain HTTP, decided earlier).
- Renaming a domain (delete and recreate instead).
- Importing mailboxes from `main`, and any synchronization with `main`.
- A **DNS check** button that looks up published records (recommended by Epic 2 as a suggestion). It is **not** built in this epic unless the epic owner decides otherwise (see section 11).
- Translating the admin interface (English only in v1).
- Anything that requires changing the formats fixed in Epics 1 to 3. If a format must change, it goes back through a documented change to `reference/FORMAT.md`, and the owner decides.
- Production hardening and the install procedure (Epic 5), and the staging trial with a real `main` (Epic 6).

## 4. Test fixtures

Reuses the fixtures of Epics 1 to 3, plus:

| Item | Value |
|---|---|
| Reference state | `reference/state/settings.example.toml` and `reference/state/mail.example.toml` (the fixture domains and mailboxes) |
| Reference output | `reference/generated/` and `reference/dns-output/` (the files the renderers must reproduce exactly) |
| Extra state fixtures | `admin/tests/fixtures/`: an **empty** state; a state with **one domain and no mailboxes**; a state with a **disabled** domain; a state with the **catch-all** on and off; a **large** state (generated by a script: 20 domains, 1000 mailboxes); and a set of **invalid** states and invalid inputs (see E4-02) |
| Fake control layer | an in-memory implementation of the container controls, able to **inject a failure at any named step** |
| Admin account for tests | created at first run by the test, never a fixed password committed for production use |
| Third domain | `third.test` (as in E2-09), used for add and remove scenarios |

## 5. Target layout (additions)

```
/
├── compose.yaml                       adds: admin (Docker socket, config volume rw, keys volume rw, port 8080 on an internal interface)
├── compose.release.yaml               adds: admin
├── admin/
│   ├── Cargo.toml, Cargo.lock
│   ├── Dockerfile                     multi-stage: build, then a small runtime image
│   ├── src/
│   │   ├── main.rs                    startup, configuration from environment
│   │   ├── state/                     model, validation, reading and writing the state files
│   │   ├── render/                    one renderer per generated file and per displayed text
│   │   ├── secrets/                   password hashing, handling of plaintext
│   │   ├── docker/                    control layer: trait, real implementation, fake
│   │   ├── apply/                     plan, execute, verify, rollback, journal, reconcile
│   │   ├── web/                       routes, sessions, authentication, security headers
│   │   └── status/                    health, queue, logs
│   ├── templates/                     HTML templates
│   ├── static/                        the one small script file and the stylesheet (no external resources)
│   └── tests/
│       ├── fixtures/
│       └── snapshots/
├── prototype/tests/scenarios/         new scenarios, numbered from 68
└── docs/
    ├── FINDINGS-E4.md                 results and decisions for this epic
    └── OPERATOR-GUIDE.md              the administrator's guide
```

## 6. Hypotheses to confirm or refute

Each gets a **PASS / FAIL / CHANGED** result in `FINDINGS-E4.md`.

| ID | Hypothesis | Tickets |
|---|---|---|
| A1 | The renderers reproduce every file in `reference/generated/` and `reference/dns-output/` **byte for byte** from the reference state, for every fixture state including the empty state, and are fully deterministic. | E4-04 |
| A2 | Password hashes produced by the chosen library are **accepted by Dovecot**, for all kinds of passwords (long, Unicode, special characters), and plaintext passwords never reach logs or storage. | E4-03 |
| A3 | The Docker control layer can run commands in the other containers (with arguments and standard input, capturing output and exit codes, with timeouts), restart them and wait for health, and read logs, **using only the Docker API**, and does so only for a fixed set of known commands. | E4-05 |
| A4 | The apply pipeline is **all or nothing from the user's point of view**: after any change, the system is either fully in the new, verified state or fully back in the previous one. The ordering rules (for example, the signer before mailboxes) always hold. | E4-06, E4-07, E4-08 |
| A5 | Killing the service at **any step** of an apply leaves a state that the service **repairs by itself** when it starts again, with no manual action. | E4-09 |
| A6 | Applying is **idempotent**, and keys are never recreated or overwritten for a domain that already has one. | E4-08, E4-15 |
| A7 | Concurrent requests are **serialized**, and each user action gets a clear, accurate result. | E4-07, E4-12, E4-13 |
| A8 | The **preview** of a bulk edit shows exactly what will be applied, nothing more and nothing less, and bad input is reported with line numbers before anything changes. | E4-13 |
| A9 | The interface meets its **security requirements**: only the administrator can use it, login is throttled, state-changing requests are protected against forgery, no secret is shown or logged, and the service can run **only** the commands on its fixed list. | E4-10, E4-15 |
| A10 | The **status page** is accurate (component health, queue size and age, recent logs), and the **flush queue** and **re-apply** actions work. | E4-14 |
| A11 | With a large installation (20 domains, 1000 mailboxes) the interface stays usable and an apply, including verification, completes within an agreed time. | E4-07, E4-08, E4-15 |

## 7. Fallbacks if a hypothesis fails

Decided in advance.

| Fallback ID and failure | Fallback |
|---|---|
| F1: A2 fails (the library's hashes are not accepted by Dovecot in some cases) | Produce hashes by running Dovecot's own password tool inside the `imap` container (the plaintext passes through standard input, never through arguments). Slower but certain. Acceptable in this sealed environment. |
| F2: A3 fails (the Docker library lacks something needed, such as standard input for exec) | Talk to the Docker API directly with a small HTTP client for the few calls needed. The control-layer interface does not change, so nothing above it is affected. |
| F3: A4 fails (cannot make the change atomic across containers) | Keep **all or previous** by rollback with verification, and provide an explicit **repair** action that re-renders everything from the state files. The user always sees one of two outcomes: applied and verified, or rolled back. |
| F4: A5 fails (recovery after a kill is unreliable) | Add an explicit **repair on start** step that always re-renders and reapplies from state, and a **repair** button, before anything else is accepted. Accept a short delay at startup. |
| F5: A11 fails (apply is too slow at scale) | Batch lookups into single commands inside the containers, verify password hashes for the changed mailboxes only up to a limit and verify the rest structurally, and run independent checks in parallel. Record the verification coverage that results. |
| F6: A9 fails (a protection cannot be met with the chosen approach) | Tighten rather than relax: disable the feature, or require re-entering the administrator's password for sensitive actions. |
| F7: the interface cannot be built with server-rendered pages and one small script | Add a very small amount of plain browser script for the specific page. No framework, no build step, no external resource. |

## 8. Tickets

| ID | Title | Layer | Size | Depends on |
|---|---|---|---|---|
| E4-01 | Project skeleton, container image and CI for the Rust service | Foundation | M | Epic 3 closed |
| E4-02 | State model, validation and safe file handling | Core | L | E4-01 |
| E4-03 | Password hashing and secret handling | Core | M | E4-02 |
| E4-04 | Renderers and snapshot tests against the reference files | Core | L | E4-02 |
| E4-05 | Docker control layer and its fake | Control | L | E4-01 |
| E4-06 | Apply planning: the diff and the ordered steps | Apply | M | E4-02, E4-04 |
| E4-07 | Apply execution: staging, swap, reload and rollback | Apply | L | E4-05, E4-06 |
| E4-08 | Verification, key creation and mail-data deletion | Apply | L | E4-07 |
| E4-09 | Crash recovery, drift detection and reconciliation | Apply | L | E4-08 |
| E4-10 | Web foundation: sessions, login, protections, templates | Interface | L | E4-02, E4-03 |
| E4-11 | First-run setup and the settings page | Interface | M | E4-10, E4-07 |
| E4-12 | Domains pages | Interface | L | E4-11, E4-08 |
| E4-13 | Mailboxes pages and bulk edit with preview | Interface | L | E4-12 |
| E4-14 | Status page and operations (queue, logs, flush, re-apply) | Interface | M | E4-10, E4-05, E4-09 |
| E4-15 | End-to-end scenarios, scale test, security tests and CI | Integration | L | E4-13, E4-14 |
| E4-16 | Operator guide | Integration | S | E4-13, E4-14 |
| E4-17 | Findings report and go/no-go | Integration | S | all other tickets |

Suggested order: 01, then 02, 03 and 05 in parallel, 04, then 06, 07, 08, 09 in sequence, 10 started in parallel with the apply layer, then 11, 12, 13, 14, then 15 (started early and grown), 16, 17.

Sizes are rough: S about half a day, M about one day, L two to four days.

## 9. Definition of done for the epic

1. `docker compose up` brings up the whole appliance including `admin`, from an empty state, with the administrator completing first-run setup in the browser, and no file written by hand.
2. Every hypothesis A1 to A11 has a result with evidence in `docs/FINDINGS-E4.md`.
3. Through the interface, an administrator can: add a domain, add mailboxes one by one and in bulk, change a password, delete a mailbox, turn the catch-all on and off, delete a domain, change settings, and see the status. After each action, mail flows as the PRD says, with no other manual step, and the change has been verified automatically.
4. A deliberately failing change is **rolled back**, the previous behavior is intact, and the interface says what happened (PRD AC-5 to AC-11a).
5. Killing the service at any step of an apply is repaired on the next start.
6. The state files are plain text, readable and editable by hand, and the interface can re-apply after a hand edit.
7. The generated files match the reference byte for byte, and the build fails if they do not.
8. The scenario suite, extended with scenarios 68 and up, passes three times in a row, and the pipeline runs it with `admin` included.
9. The `admin` image is built, tested and published by the pipeline on every push to `main`.
10. `docs/OPERATOR-GUIDE.md` was followed by someone who did not write it.
11. `technical.md` is updated: every **(verify)** marker for the admin service is resolved, and any change to the design is reflected.
12. A go/no-go decision for Epic 5 is recorded.

## 10. Risks specific to this epic

- **The service is the most powerful component and the one we wrote ourselves.** It holds the Docker socket. A flaw in its input handling is not just a web vulnerability, it is control of the host. The defense is layered: strict, typed validation of every input; **no shell, ever** (commands are fixed lists of arguments, with user values passed as separate arguments or standard input); a **fixed set of known commands**; authentication and request protection; and no exposure beyond the internal interface.
- **Drift between the reference and the renderer.** If the renderer and the reference files disagree, either the reference is wrong (a decision recorded in `FORMAT.md`) or the renderer is. The snapshot tests exist so the disagreement is found **at build time**, never in production.
- **Half-applied state.** Writing files in several containers' views, reloading several services, and restarting a signer is a sequence that can fail in the middle. The pipeline's rules (staging, snapshot, ordered reload, verification, rollback, journal) exist for this reason, and the crash tests (E4-09) are the proof. They are not optional.
- **Regenerating a key by accident.** Documented in Epic 2 as the most dangerous mistake. A test must prove it cannot happen through any path: a re-apply, an edit, a restart, a crash recovery, or a bulk edit.
- **Plaintext passwords.** They pass through the browser, memory and, possibly, a command's standard input. They must never reach a log, a state file, an error page, a command-line argument, a journal or a snapshot. A test searches for them.
- **Verification that gives false confidence.** A check that passes because it tested the wrong thing is worse than no check. Every verification must be shown, by a deliberate break, to be able to fail.
- **Scale.** One command per address in a bulk change would make an apply slow. The batching design is part of the work, not an optimization for later.
- **Scope creep.** The interface is plain: forms, tables and messages. No dashboards, charts, themes or extra features.

## 11. Open decisions for the epic owner

None of these block the start, but each must be settled before the epic ends.

- **Password rules** for mailboxes: a minimum length, and whether the interface offers a generated password. (Default proposed: minimum length of 10, with a generate button.)
- **Maximum sizes:** the largest number of domains and mailboxes the interface must handle (proposed target: 20 domains and 1000 mailboxes) and the apply time considered acceptable (proposed: under 30 seconds including verification).
- **DNS check button** (Epic 2 recommendation): in or out of v1. Default: out.
- **Apply history:** how many recent results are kept and shown (proposed: the last 20, in a plain text file).
- **Download of the state:** whether the interface offers a download of `settings.toml` and `mail.toml` for backup. (If yes, the password hashes in `mail.toml` are sensitive, and the download needs the administrator's password again.)
- **Session lifetime** of the administrator (proposed: 8 hours of inactivity limit of 30 minutes).

## 12. Conventions

The conventions of the earlier epics apply: one branch per ticket, comments in configuration files, evidence stored in `docs/evidence/E4-xx/`, every test command recorded in the ticket, and every failure's log lines saved before anything is changed. Results go to `docs/FINDINGS-E4.md`, even when everything passes.

Additional rules for this epic, because it is application code:

- **Tests first for the core.** The state, render and plan layers are pure functions and are written with their tests. No code in those layers may talk to the network, the Docker socket or the clock without going through an interface.
- **Formatting and lints are enforced** in CI. The build fails on formatting differences, on warnings, and on test failures.
- **No unsafe code**, and no new dependency without a written reason in the ticket that adds it (what it does, why not do without, its maintenance state and license).
- **Errors are values with meaning.** Every failure shown to the administrator has a stable, readable message, and the full technical detail goes to the log, never to the page.
- **Every command run in a container is listed in one place** (the control layer's list of known commands), and each is covered by a test.
