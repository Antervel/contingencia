# EPIC 2: DKIM signing (`dkim` container)

**Project:** Contingency Mail Appliance
**Epic ID:** E2
**Status:** Blocked until Epic 1 closes with GO (or GO WITH CHANGES)
**Source documents:** `contingency-appliance-PRD.md`, `technical.md` (sections 3.3, 3.4, 12), `epic-1-mta-imap/docs/FINDINGS.md`

---

## 1. Why this epic exists

Users send mail from webmail while `main` is down. Mail leaving the appliance for the outside world must carry a **DKIM signature** for the sender's domain, or receiving servers will likely treat it as suspicious or reject it. Mail that the appliance merely **relays to `main`** must stay exactly as it arrived, with no signature added by us.

So the signer must run **only on the authenticated submission path (port 587)** and never on port 25. The planned component is **dkimpy-milter**, installed from Debian's package, in its own container (`dkim`), attached to Postfix as a milter over the private network.

Three things in `technical.md` are still marked **(verify)** and are the reason this is an epic and not a configuration chore:

1. **Configuration format.** We do not yet know whether the Debian version of dkimpy-milter can sign for **several domains, each with its own key**, from one running instance, and how that is expressed in its configuration. The answer decides what the Rust admin service has to generate.
2. **Container behavior.** A milter designed for a normal server must run in the foreground in a container, drop privileges, and send its logs to the container's output.
3. **Failure behavior.** If `dkim` is unavailable, what happens to webmail users, and, critically, does it have **no effect at all** on receiving and queuing mail?

The epic also settles a design point that the earlier documents glossed over: **where the private keys live.** `technical.md` currently puts them in the shared config volume, which `mta` and `imap` can read. A private signing key should be readable only by the signer. This epic resolves it.

As in Epic 1, the result is a working system built with hand-written files, plus **reference files**, an **automated test script**, and a **findings report** with a go/no-go.

## 2. Prerequisites

- Epic 1 is closed with the tag `e1-complete` and a GO or GO WITH CHANGES decision in `epic-1-mta-imap/docs/FINDINGS.md`.
- The `mta` and `imap` prototype passes `prototype/tests/run-all.sh`.
- The CI/CD pipeline from E1-13 is working, so the `dkim` image can be added to it in this epic.
- If Epic 1 applied any fallback that touches submission (port 587, sender enforcement, SASL), read it first. This epic builds directly on that service.

## 3. Scope

### In scope

- The `dkim` container: Debian base, dkimpy-milter from the Debian package, one process in the foreground, logs to standard output, health check.
- Multi-domain signing configuration, with one key per domain and one fixed selector.
- Key generation procedure, key file format, key storage, ownership and permissions, and isolation from other containers.
- Attaching the milter to the Postfix **submission service only**, in signing-only mode.
- An independent way to **verify signatures** in tests, with a small test-only DNS service.
- Signing policy: algorithm, canonicalization, signed headers, behavior for domains that are not configured.
- Proof that port 25 and relayed mail are unaffected, including existing sender signatures surviving the relay.
- Failure and restart behavior of the signer.
- How key and domain changes are applied (the part the admin service will automate).
- The DNS records an administrator must publish (DKIM record, and the suggestions for SPF and DMARC shown in the PRD), and coexistence with `main`'s own DKIM selector.
- Reference files and the format specification for everything the admin service will generate for `dkim`.
- Automated scenarios added to the existing suite, and `dkim` added to the CI/CD pipeline.

### Out of scope

- Roundcube, identities and the user's sending experience (Epic 3).
- The Rust admin service and any automatic generation (Epic 4). Everything here is hand-written, then specified.
- Key rotation procedures, and signing with a second (Ed25519) key. Noted as later work.
- Inbound DKIM, SPF or DMARC checking (excluded by the PRD), including DMARC reports.
- Publishing real DNS records. A human does that (PRD assumption). The epic only specifies and tests the records.
- Real-world deliverability testing against public mailbox providers (Epic 6, staging trial).

## 4. Test fixtures

Reuses everything from Epic 1 (`EPIC.md` section 3 there), plus:

| Item | Value |
|---|---|
| Signing domains | `client.test` and `other.test` |
| Selector for the appliance | `backup` (fixed setting; see below) |
| Selector used by the fake `main` | `mail` (pretend `main` already publishes a key under this name) |
| Key type and size | RSA, 2048 bits |
| Domain that is **not** configured | `outside.test` (used as an unexpected sender domain) |
| Test DNS service | container `dns`, answers TXT queries for the test domains, used only by tests |
| Verification tool container | container `verify`, test-only, used to run verifiers against saved messages |

**Why a different selector from `main`:** `main` almost certainly already publishes a DKIM record for the same domain under its own selector. If the appliance used the same selector with a different key, one of the two would break. The appliance therefore uses its **own selector**, and both records live side by side in DNS.

## 5. Target layout (additions to Epic 1's layout)

```
/
├── compose.yaml                       adds: dkim, and (profile "test") dns, verify
├── dkim/                              Dockerfile and entrypoint
├── prototype/
│   ├── config/
│   │   └── dkim/                      hand-written dkimpy-milter config and tables
│   ├── keys/                          hand-generated keys, one folder per domain
│   │                                  (mounted only into dkim, read-only)
│   ├── dns/                           records served by the test DNS service
│   └── tests/
│       ├── lib/dkim.sh                helpers for signing tests
│       └── scenarios/                 new scenarios, numbered from 21
├── reference/
│   └── generated/dkim/                golden files for dkim (ticket E2-11)
└── docs/
    └── FINDINGS-E2.md                 results and decisions for this epic
```

## 6. Hypotheses to confirm or refute

Each gets a **PASS / FAIL / CHANGED** result in `FINDINGS-E2.md`.

| ID | Hypothesis | Tickets |
|---|---|---|
| D1 | The Debian package of dkimpy-milter installs and runs as a **foreground** process in a container, drops privileges, and its logs can reach the container's output. | E2-01 |
| D2 | One running instance can sign for **several domains with a different key per domain**, using a configuration we can generate deterministically. | E2-02 |
| D3 | Keys can be generated with the tooling in the package, stored where **only `dkim` can read them**, and used by the milter's unprivileged user. | E2-03 |
| D4 | The milter can be attached to the Postfix **submission service only**, in **signing-only** mode, without affecting port 25. | E2-05 |
| D5 | A message submitted on 587 by an authenticated user is signed with the **key of the From domain**, the signature uses `d=` equal to that domain (aligned for DMARC), and it **verifies** with an independent verifier. | E2-04, E2-05, E2-06 |
| D6 | Mail received on port 25 and relayed to `main`, and the BCC copies, carry **no signature added by us**, and any signature the original sender added **still verifies** after our relay. | E2-07 |
| D7 | A message from a domain that is not configured is handled by a known, safe policy (passes unsigned, or is refused), without errors or crashes. | E2-06 |
| D8 | If `dkim` is down, slow or restarting, **submission fails cleanly** (nothing is sent unsigned) and **port 25 is completely unaffected**. | E2-08 |
| D9 | Adding or removing a domain or key takes effect through a defined, minimal action (expected: restart of the `dkim` container), with acceptable downtime and a verification command. | E2-09 |
| D10 | The DNS record produced from a key is correct and publishable under the appliance's own selector, coexists with `main`'s selector, and the resulting signatures verify through real DNS lookups. | E2-04, E2-10 |

## 7. Fallbacks if a hypothesis fails

Decided in advance, like in Epic 1.

| Fallback ID and failure | Fallback |
|---|---|
| G1: D1 fails (cannot run in foreground, or logs cannot reach the output) | Add the smallest possible log forwarder inside the `dkim` container, or share a log socket. If the Debian package is unusable or too old, installing dkimpy-milter into a Python virtual environment is the option. That was rejected earlier, so it needs the epic owner's explicit approval. |
| G2: D2 fails (no multi-domain, multi-key signing in one instance) | In order of preference: (a) run **one milter process per domain** inside the `dkim` container on different ports, chained in Postfix, each configured with only its own domain; (b) generate one config per domain and manage them from the admin service; (c) switch to another signer. Option (c) changes the PRD and technical document and needs the owner's decision. |
| G3: D3 fails (key permissions cannot be made to work) | Give the key volume the group that the milter runs as, and keep the volume mounted only in `dkim` and `admin`. Another option is container secrets. |
| G4: D4 fails (cannot restrict to submission) | Attach through a Postfix restriction class or a per-service setting instead of a global one. Never attach globally. |
| G5: D5 fails (signature does not verify) | Adjust the canonicalization and the list of signed headers, and re-test. Do not publish with a failing signature. |
| G8: D8 fails (a down signer causes unsigned mail or affects port 25) | Set the milter's default action to temporary failure on the submission service only, and make sure port 25 has no milter reference at all. |
| G9: D9 fails (a change needs more than a restart, or restart disturbs users unacceptably) | The admin service batches changes and restarts `dkim` once per apply, outside business-hours messaging if the client wants it. |

## 8. Tickets

| ID | Title | Size | Depends on |
|---|---|---|---|
| E2-01 | `dkim` container: image, foreground run, logs, health check | M | Epic 1 closed |
| E2-02 | Multi-domain signing configuration model | M | E2-01 |
| E2-03 | Key generation, storage, permissions and the selector | M | E2-01 |
| E2-04 | Test DNS service and independent signature verification | M | E2-03 |
| E2-05 | Attach the milter to the submission service only | L | E2-02, E2-03, E2-04 |
| E2-06 | Signing policy and message-content scenarios | M | E2-05 |
| E2-07 | Receiving and relaying stay unsigned and unaffected | M | E2-05 |
| E2-08 | Failure behavior: signer down, slow, restarted | M | E2-05 |
| E2-09 | Applying key and domain changes | M | E2-06, E2-08 |
| E2-10 | DNS records, SPF and DMARC suggestions, coexistence with `main` | S | E2-06 |
| E2-11 | Reference files and format specification for `dkim` | M | E2-09, E2-10 |
| E2-12 | Automated scenarios and the CI/CD pipeline | M | E2-05 (grows with each ticket) |
| E2-13 | Findings report and go/no-go | S | all other tickets |

Suggested order: 01, then 02 and 03 in parallel, 04, 05, then 06, 07 and 08 in any order, then 09, 10, 11, with 12 started right after 05 and finished last, and 13 last.

Sizes are rough: S about half a day, M about one day, L one to two days.

## 9. Definition of done for the epic

1. `docker compose up` starts `dkim` together with `mta` and `imap` from a clean checkout, and all are healthy.
2. Every hypothesis D1 to D10 has a recorded result with evidence in `docs/FINDINGS-E2.md`.
3. Mail submitted through port 587 as `alice@client.test` and `carol@other.test` is signed with the correct per-domain key, and the signatures verify through DNS lookups with an independent verifier.
4. Mail on port 25 is never signed by us and its existing signatures stay valid.
5. With `dkim` stopped, submission fails cleanly and port 25 works exactly as before.
6. The scenario suite, extended with the DKIM scenarios, passes three times in a row.
7. `reference/generated/dkim/` and the format specification exist, and `FORMAT.md` includes the `dkim` apply sequence.
8. `technical.md` is updated: every **(verify)** marker for DKIM is resolved, and the key storage design is corrected if the epic changed it.
9. The `dkim` image is built, tested and published by the pipeline on every push to `main`.
10. A go/no-go decision for Epic 3 (`webmail`) is recorded.

## 10. Risks specific to this epic

- **A signature that "looks present" but does not verify.** The presence of a DKIM header proves nothing. Every signing test must verify the signature with an independent tool, through DNS. This is the main discipline of the epic.
- **Signing the wrong thing.** A signature for the wrong domain, or with the wrong key, still verifies against a wrong DNS record that someone published. Tests must check that the signing domain equals the **From header** domain.
- **Header-From versus envelope sender.** The sender enforcement from Epic 1 checks the **envelope** sender. A user could set a different address in the **From header**, and the signer would sign it as long as the domain is configured. This epic only records the behavior (ticket E2-06). Restricting it is a webmail concern for Epic 3.
- **Silent unsigned mail.** If the signer fails open, users believe mail was sent normally while receivers reject it. The failure mode must be decided and tested (E2-08).
- **Keys leaking through shared volumes.** Resolved by E2-03, but easy to undo by accident when the admin service is built.
- **Version drift.** The package version in the pinned Debian release must be recorded, because behavior and configuration options differ between versions.
- **Scope creep.** Webmail identities, DMARC reports, and the admin service must not be started here.

## 11. Conventions

The conventions of Epic 1 apply: one branch per ticket, comments in every configuration file, evidence stored in `docs/evidence/E2-xx/`, every test command recorded in the ticket, and every failure's log lines saved before anything is changed. Results go to `docs/FINDINGS-E2.md`, even when everything passes.
