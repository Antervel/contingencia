# EPIC 5: Hardening and packaging

**Project:** Contingency Mail Appliance
**Epic ID:** E5
**Status:** Blocked until Epic 4 closes with GO (or GO WITH CHANGES)
**Source documents:** `contingency-appliance-PRD.md` (section 8, IR-1 to IR-8, FR-20 to FR-23), `technical.md` (sections 2, 6, 7, 12), `epic-5-hardening/INPUTS.md` (created at the end of Epic 4), and the findings of Epics 1 to 4

---

## 1. Why this epic exists

After Epic 4, the product **works**: an administrator can run the appliance from a web page, and the mail system does what the PRD says. But "works in the lab" is not "can be installed, trusted and operated by a client for years". Many things that the earlier epics deliberately postponed are still open:

- The prototype publishes ports, mounts test files, and starts services in whatever order Compose chooses. A **production Compose definition** with a defined start-up order, truthful health checks, restart behavior, resource limits and log limits does not exist yet.
- Mail on port 25 has **no TLS** configuration. Other mail servers will try to encrypt, and the client will expect them to succeed.
- The containers run with the default Docker privileges. Some of them (the mail server, the mailbox server) need a few, most need none, and the admin service holds the Docker socket. Nobody has measured the **minimum** each needs.
- **Backups and restores** have been mentioned in every epic ("back up the keys") and tested in none, except the small restore in the operator guide.
- There is no **installer kit**: no list of variables to set, no check that a host is ready, no script that proves an installation works, no release bundle for an environment that **cannot reach the registry** (a sealed environment, `technical.md` 12.7).
- **Upgrades** have not been tried: from one release to the next, with data and keys preserved, and a way back.
- The documents for the people who keep it running (what to do when `main` goes down, when it returns, when a certificate expires, when a disk fills) do not exist yet.
- There has been no **security review** of the whole product, only of its parts.

This epic closes those gaps. It produces what Epic 6 needs to prove the product against a real `main`: **an installable, hardened, documented, upgradeable release**, plus the evidence that it survives the failures a real host will inflict on it.

One property is checked more carefully than any other, because it is the reason the product exists: **the mail function must not depend on the admin service.** If `admin` stops, crashes or is being upgraded, mail must still be received, copied, queued, delivered to `main`, read in webmail, and signed on sending. (Hypothesis P10.)

## 2. Prerequisites

- Epic 4 is closed with the tag `e4-complete` and a GO or GO WITH CHANGES decision in `epic-4-admin/docs/FINDINGS-E4.md`.
- `epic-5-hardening/INPUTS.md` exists. It is the single index of everything this epic needs from earlier work, created by ticket E4-17. If it is missing or incomplete, stop and ask.
- The scenario suite (01 to 97) passes, and the pipeline builds, tests and publishes `mta`, `imap`, `dkim` and `admin`, and pins `webmail`.
- A **test host**: a clean virtual machine with a supported operating system and the container tools installed, used for the install, reboot, upgrade and disaster-recovery tests. A **second host** on the same network, used as the "outside" (for port scans and for testing mail from another machine). Both are needed from the first ticket.

## 3. Scope

### In scope

- The **install-time configuration**: every variable, its default, its validation, and where secrets live.
- The **production Compose definition**: start-up order, health checks, restart behavior, stop behavior, resource limits, log limits, volumes, networks, published ports.
- **Container hardening**: privileges, capabilities, file systems, users, images, and a script that audits them.
- **Mail TLS** on port 25 and the handling of certificate renewal without losing mail.
- **Network exposure** and a host firewall template (including the way Docker bypasses ordinary host firewall rules).
- **Persistence, backup and restore** of every volume, disk-full behavior, and a full restore drill.
- **Host and operations requirements**: time, reboot, daemon settings, sizing, and monitoring hooks.
- The **installer kit**: variable template, readiness check, guided install, and an install verification script, all testable.
- The **release process**: versioning, the release manifest, the **offline bundle** for a sealed environment, upgrade and rollback including state migration.
- **Runbooks** for the situations the product exists for, and the checklists for `main` and for DNS.
- A **security review** and threat model of the whole product, with external-style scans.
- **Failure drills** on a production-like host.
- The consolidated **installation documentation**, tested by someone who did not write it.
- CI checks for all of the above.

### Out of scope

- The staging trial with the **real `main`**, real DNS, the real terminator and real mail providers (Epic 6). This epic uses a fake `main` and a private test certificate authority.
- New product features. If hardening requires a behavior change, it goes through a documented decision.
- A monitoring system, a log archive or an alerting service. The epic provides **hooks and a check script**, not infrastructure.
- Configuring `main`, the client's terminator, the client's firewall, or the client's DNS. The epic writes **instructions** for them.
- High availability of the appliance itself, clustering, or multiple appliances.
- Disk or backup encryption **implemented by the product**. The epic gives the requirement and the guidance for the host.
- Spam and virus filtering (excluded from the product).

## 4. Test fixtures and environment

Reuses the fixtures of Epics 1 to 4, plus:

| Item | Value |
|---|---|
| Test host | A clean VM with the supported operating system, Docker and Compose at the minimum supported versions, and no other software. Snapshots taken before each destructive drill so it can be reset. |
| Outside host | A second VM or machine on the same network, with a port scanner, a TLS scanner, an SMTP client and a web client. Plays the internet and the client's staff network. |
| Private test certificate authority | A small CA created for tests, trusted by the test containers and the outside host. Issues certificates for `backup.client.test` (the appliance's host name) and for the test terminator. |
| Short-lived certificates | Certificates valid for a few minutes, to test renewal and expiry quickly. |
| Fake `main` | As before, plus a mode where it **accepts connections and then stalls**, to test long deferrals. |
| Accelerated queue lifetime | A test setting that shortens the 100-day queue lifetime to minutes, used only in drills, never in the release configuration. |
| Release candidate | A tagged build of everything, used for install, upgrade and offline tests. Two candidates (N and N+1) are needed for upgrade tests. |
| Large state | The 20-domain, 1000-mailbox state from Epic 4, for backup size and restore time. |

## 5. Target layout (additions)

```
/
├── compose.release.yaml               final production definition (pinned images, no prototype-only settings)
├── install/
│   ├── .env.example                   every install-time variable, commented
│   ├── preflight.sh                   readiness check of a host (read-only)
│   ├── install.sh                     guided installation (idempotent)
│   ├── verify-install.sh              non-destructive proof that an installation works
│   ├── check.sh                       status check for the client's monitoring (exit codes)
│   ├── backup.sh, restore.sh          volume backup and restore
│   ├── audit-hardening.sh             checks the running containers against the hardening rules
│   ├── tls/                           certificate hook scripts and examples
│   ├── firewall/                      host firewall templates
│   └── bundle/                        offline bundle builder and loader
├── drills/                            scripted failure drills for a production-like host
├── docs/
│   ├── INSTALL.md                     consolidated installation guide
│   ├── UPGRADE.md                     upgrade and rollback procedure
│   ├── RUNBOOKS.md                    what to do when ...
│   ├── DNS-CHECKLIST.md               every DNS item for a domain
│   ├── MAIN-SERVER-CHECKLIST.md       what to do on the client's main server
│   ├── SECURITY.md                    threat model, review results, residual risks
│   ├── HARDENING.md                   the hardening rules and their exceptions
│   ├── SIZING.md                      requirements and sizing
│   ├── RELEASE.md                     how releases are made
│   └── FINDINGS-E5.md                 results and decisions for this epic
└── .github/workflows/                 extended: installer kit tests, hardening audit, release workflow
```

## 6. Hypotheses to confirm or refute

Each gets a **PASS / FAIL / CHANGED** result in `FINDINGS-E5.md`.

| ID | Hypothesis | Tickets |
|---|---|---|
| P1 | From empty volumes, the whole stack reaches the all-healthy state **in a defined order with no manual step**, and after a host reboot it returns to service **by itself**, within the target time. | E5-02, E5-07, E5-12 |
| P2 | Every health check **reflects the real condition** of its service: it passes when the service works and fails when it is broken, and the start-up order prevents any service from starting with missing configuration. | E5-02 |
| P3 | The hardening rules (minimum privileges, no new privileges, restricted file systems, resource limits) are applied to **every** container **without breaking any scenario**, and an automated audit confirms them. | E5-03 |
| P4 | Mail TLS works for inbound and outbound mail, certificate **renewal takes effect without losing or refusing mail**, and the settings do not reject legitimate older senders. | E5-04 |
| P5 | Only the intended ports are reachable, from the **outside host** and from other machines; every internal port is unreachable; and the host firewall template works **despite** Docker's own firewall rules. | E5-05 |
| P6 | The backup and restore procedure restores a **working appliance** (state, keys, stored mail, queue) on a clean host within the target time, **without regenerating any key** and without changing DNS. | E5-06 |
| P7 | Disk-full and resource exhaustion on any volume are **safe**: no silent loss of mail, a clear condition in the status page and the check script, and a full recovery when space returns. | E5-06, E5-12 |
| P8 | The installer kit installs a working appliance on a clean host from the documents alone, **online and offline**, idempotently, and the readiness check catches the common mistakes. | E5-01, E5-08, E5-09, E5-13 |
| P9 | An **upgrade** from release N to N+1, including any state migration, preserves data, keys and behavior, and the **rollback** to N works. | E5-09 |
| P10 | The mail function **does not depend on `admin`**: with the admin service stopped, crashed, restarting or upgrading, mail is received, copied, queued, relayed, read, sent and signed. | E5-12 |
| P11 | The security review finds **no unaddressed high-risk item**, and every residual risk is documented with its assumption and accepted by the owner. | E5-11 |

## 7. Fallbacks if a hypothesis fails

Decided in advance.

| Fallback ID and failure | Fallback |
|---|---|
| F2: P2 fails (a health check cannot tell a broken service from a healthy one) | Make the check test a **real operation** (a lookup, a connection with a protocol exchange) instead of a bare port check, and record the extra cost. |
| F3: P3 fails (a hardening rule breaks a service) | Relax **only that rule for only that container**, document the exception and the reason in `HARDENING.md`, and make the audit script expect it. Never relax a rule globally. |
| F4: P4 fails (the TLS settings reject legitimate senders) | Return to opportunistic TLS with the most tolerant protocol settings that are still acceptable (record them), and accept unencrypted delivery for senders that cannot do better, as every public mail server must. |
| F5: P5 fails (Docker publishes a port the host firewall does not cover) | Bind the published ports to **specific addresses**, and use the Docker-specific firewall chain in the template. |
| F6: P6 fails (the restore needs manual repair) | Fix the procedure and the scripts. If a part cannot be restored consistently while running, **require a short stop of `mta` and `imap` for the backup window** and document it. |
| F7: P7 fails (a full volume causes loss or a hang) | Add a **free-space guard** in the check script and the status page (warning at a threshold), and make the affected service refuse mail with a temporary error **before** the volume is completely full, so the sender keeps and retries it. |
| F8: P8 fails (the kit cannot be made reliable in the sealed environment) | Reduce the guided install to documented manual steps plus the readiness and verification scripts, which are the parts that matter most. |
| F9: P9 fails (an upgrade loses data or cannot roll back) | Require a **backup before every upgrade** as a hard step of the procedure (the script refuses to continue without it), and mark any upgrade that includes an irreversible migration in the release notes. |
| F10: P10 fails (mail depends on `admin`) | This is a **design defect**. Find and remove the dependency (a start-up wait, a shared file, a health check). Do not mask it. If it cannot be removed, it is a NO-GO until the owner decides. |

## 8. Tickets

| ID | Title | Size | Depends on |
|---|---|---|---|
| E5-01 | Install-time configuration and secrets | M | Epic 4 closed |
| E5-02 | Production Compose definition: order, health, restart, limits | L | E5-01 |
| E5-03 | Container hardening and the audit script | L | E5-02 |
| E5-04 | Mail TLS and port 25 hardening | L | E5-02 |
| E5-05 | Network exposure and the host firewall template | M | E5-02 |
| E5-06 | Persistence, backup, restore and disk-full behavior | L | E5-02 |
| E5-07 | Host requirements, sizing and the monitoring check script | M | E5-02, E5-06 |
| E5-08 | Installer kit: readiness check, guided install, verification | L | E5-01, E5-02, E5-07 |
| E5-09 | Release process, offline bundle, upgrade and rollback | L | E5-08 |
| E5-10 | Runbooks and the checklists for `main` and for DNS | M | E5-04, E5-06 |
| E5-11 | Security review and threat model | L | E5-03, E5-04, E5-05 |
| E5-12 | Failure drills on a production-like host | L | E5-06, E5-08 |
| E5-13 | Installation documentation and the dry-run installs | M | E5-08, E5-09, E5-10 |
| E5-14 | CI for packaging and the release gates | M | E5-08, E5-09 |
| E5-15 | Findings report and go/no-go | S | all other tickets |

Suggested order: 01, 02, then 03, 04, 05 and 06 in parallel, 07, 08, 09, then 10, 11 and 12 in parallel, 13, 14 (started early and grown), 15.

Sizes are rough: S about half a day, M about one day, L two to four days.

## 9. Definition of done for the epic

1. On a **clean host**, using only the release bundle and `docs/INSTALL.md`, someone who did not write the documents installs the appliance (online and offline), completes the first-run setup, and passes `verify-install.sh`.
2. Every hypothesis P1 to P11 has a result with evidence in `docs/FINDINGS-E5.md`.
3. The production Compose definition contains **no prototype-only setting**: no test ports, no test mounts, no test profile services, no unpinned image.
4. The hardening audit passes on the running stack, every exception is documented, and the whole scenario suite still passes with the hardening applied.
5. Mail TLS works, and a certificate renewal takes effect with no lost mail.
6. A full backup and restore on a clean host brings back a working appliance with the **same keys** and a **working DNS setup unchanged**.
7. An upgrade from one release to the next, and the rollback, are demonstrated.
8. With `admin` stopped, the mail function continues (P10).
9. The security review is complete, and the owner has signed the residual risks.
10. The runbooks, the DNS checklist and the checklist for `main` exist and were exercised in at least one drill each.
11. The pipeline builds and checks the installer kit and the documents, and creates a release (manifest, bundle, checksums) from a tag.
12. `technical.md` is updated: every **(verify)** marker for these topics is resolved.
13. A go/no-go decision for Epic 6 is recorded.

## 10. Risks specific to this epic

- **Hardening that breaks a service only at runtime.** A dropped capability can fail only when a rare event happens (a log rotation, a queue cleanup, a first start). Every hardening rule is therefore tested with the **full scenario suite and the drills**, not only with a start-up check.
- **Docker and the host firewall.** Docker's published ports can bypass ordinary host firewall rules. A firewall that appears to block a port and does not is a classic hole. The outside-host port scan, not the rule file, is the proof.
- **Restores that were never tried.** A backup nobody has restored is a hope. The restore drill, on a clean host, with the large state, is mandatory, and is repeated at the end of the epic.
- **Keys in backups.** The signing keys are in the backups. Backup storage becomes a place where an attacker could sign mail as the client's domains. The guidance on protecting backups is part of the product, not an afterthought.
- **The sealed environment.** Everything that depends on the internet (pulling images, fetching packages, checking certificate revocation, time synchronization) must be examined, because the target environment may have none of it.
- **Time.** DKIM signatures, certificates, queue lifetimes and log timestamps all depend on correct time. A host with a wrong clock produces failures that look unrelated.
- **Documents that describe the lab.** The installation guide must be followed by someone **unfamiliar with the project**, on **new** machines, or it will be wrong in the first real installation.
- **Scope creep.** No new features, no extra tooling for its own sake. Each script or document exists because a person will need it at a specific moment, named in its ticket.

## 11. Open decisions for the epic owner

None block the start; each must be settled before the epic ends.

- **Supported host**: the operating systems and the minimum Docker and Compose versions the product supports.
- **Backup responsibility**: who runs backups, where they are stored, how they are encrypted, and the retention. (The epic provides scripts and guidance; the client chooses.)
- **Restore time target** (proposed: under one hour for the large state on the supported host) and **cold start time target** (proposed: under five minutes to all-healthy).
- **Image signing and the release signature**: whether to sign the release bundle and the images (the epic can implement it once the owner chooses a method), or only publish checksums.
- **Vulnerability scanning of images** (`technical.md` 12.7 said "not in v1"): whether to add a scan to the pipeline, and whether it blocks a release or only reports.
- **Guided installer or documents only**: whether `install.sh` is part of the product (recommended), or only the documents and the readiness and verification scripts.
- **Log retention**: how much log history stays on the host (the container logging limits), and whether the client collects logs elsewhere.
- **Monitoring**: which signals the client's monitoring should watch, and how (the check script's exit codes, plain port and page checks, or both).
- **Security review sign-off**: who signs the residual risks for the client.

## 12. Conventions

The conventions of the earlier epics apply: one branch per ticket, comments in every configuration file and script, evidence stored in `docs/evidence/E5-xx/`, every test command recorded in the ticket, every failure's log lines saved before anything is changed, and results in `docs/FINDINGS-E5.md` even when everything passes.

Additional rules for this epic, because it produces scripts and operational documents:

- **Scripts are small, readable and safe.** Each script states what it does in its first lines, fails on any error, never deletes anything without an explicit option, prints what it is about to do, and has a **dry-run** mode where it changes anything. Every script is checked with a script linter in CI.
- **Every script and document is tested on a clean machine.** "It works on my laptop" is not evidence.
- **Documents contain commands that were run.** Every command in a document was copied from a terminal where it worked, and the document ends with the version and date it was checked against.
- **No secret in any script, document, example file, log or output.** Examples use obviously fake values.
- **Everything the client's staff must do is written for a tired person at 3 a.m.:** short steps, the expected result after each step, and what to do if it is not what was expected.
