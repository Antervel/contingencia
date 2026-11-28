# EPIC 3: Webmail (`webmail` container)

**Project:** Contingency Mail Appliance
**Epic ID:** E3
**Status:** Ready to start — the go decision from Epic 2 was **GO** (recorded in `docs/FINDINGS-E2.md`, ticket E2-13)
**Source documents:** `contingency-appliance-PRD.md`, `technical.md` (sections 3.3, 3.4, 5), `docs/FINDINGS-E2.md` (Epic 2 findings report)

---

## 1. Why this epic exists

While `main` is down, users send mail from webmail through the appliance. Epic 2 proved that the
appliance can sign that mail correctly (DKIM) and fail safely. The next step is the piece the users
actually interact with: the **webmail** container itself — Roundcube — with its sending experience,
its identity handling and its behaviour when submission fails temporarily.

## 2. Prerequisites

- Epic 2 (`dkim`) is closed with the tag `e2-complete` and a **GO** decision in `docs/FINDINGS-E2.md`
  (ticket E2-13). The `dkim` image is built, tested and published by the pipeline; the milter is
  attached to the Postfix **submission** service only, in **signing-only** mode, with
  `milter_default_action = tempfail`.
- The authenticated submission path (SASL via Dovecot, sender enforcement, rate limit) from Epic 1
  is in place and covered by the automated suite (scenarios 14–18).

## 3. Scope

### In scope

- The `webmail` container (official Roundcube image, SQLite on a persistent volume).
- Webmail configuration: SMTP host `mta` port 587 (submission, authenticated), IMAP host `imap`
  port 143 (or LMTP for sending), TLS handling behind the external SSL terminator.
- Webmail sending behaviour: user sends as their own address (`a@something.com`), the message goes
  through submission and is DKIM-signed by the appliance (Epic 2).
- User-facing handling of the temporary submission failure recorded in Epic 2 (signer down / restarting).

### Out of scope

- The Rust `admin` service and automatic file generation (Epic 4).
- TLS on port 25, install documentation, production hardening (Epic 5).
- Full integration tests of the whole appliance and the staging trial with a real `main` (Epic 6).
- Spam and virus filtering, inbound DMARC (excluded from the product).

## 4. Facts this epic receives from Epic 2 (E2-13)

### 4.1 Submission behaviour (from `docs/FINDINGS-E2.md`, ticket E2-13)

- Authenticated submission through port 587 is signed with the DKIM key of the **From domain**
  (`d=` equals the From domain, selector `backup`).
- Mail relayed to `main` on port 25 and copies/BCC mail are **not** signed by the appliance; sender
  signatures survive the relay and verify.
- When the signer is down, restarting or hung, submission **fails with a temporary failure** and
  **nothing is ever sent unsigned**; port 25 is completely unaffected.

### 4.2 Sender finding (from `docs/FINDINGS-E2.md`, ticket E2-13)

- The signer signs the domain of the **From header**, while the submission sender check (Epic 1,
  FR-17) enforces the **envelope** sender. The two are not compared.
- Webmail must therefore reconcile the two before letting a user send (Epic 3 responsibility).

### 4.3 User-facing text for a temporary failure (from `docs/FINDINGS-E2.md`, ticket E2-13)

- When submission fails temporarily (signer down, restarting, slow), the webmail user sees a
  temporary failure; the recommended user-facing sentence to surface (advice to try again, nothing
  was lost) is an input for this epic.

## 5. Hypotheses to confirm or refute in this epic

- H3: a webmail user can send as their own address only, and the submission path signs correctly
  end to end through Roundcube.
- H4: a temporary submission failure surfaces to the user with an understandable message and does not
  lose the message silently.

## 6. Tickets

| ID | Title | Size | Depends on |
|---|---|---|---|
| E3-01 | `webmail` container: image, forward chain, compose wiring | M | E2 (GO) |

## 7. Definition of done for the epic

1. `docker compose up` brings the whole appliance (including `webmail`) up healthy.
2. A user logs in with `a@something.com` and sends; the recipient receives mail with a valid DKIM
   signature (via the appliance signer).
3. A user cannot send as another user's address.
4. A temporary submission failure surfaces to the user with the agreed text and nothing is lost.
5. The full automated suite (scenarios 01–28 plus the webmail scenarios added in this epic) passes.

## 8. Risks specific to this epic

- Roundcube behaviour behind a temporary SMTP failure is unknown until built (Epic 2 recorded it as an
  open question).
- Header-From versus envelope sender handling must be closed in the webmail layer (Epic 2 finding).

## 9. Conventions

Same as the other epics: one branch per ticket, results in the findings files, evidence in
`docs/evidence/`, automated scenarios in `prototype/tests/scenarios/`, CI/CD in
`.github/workflows/images.yml` (the `webmail` image will be added to the pipeline in a later ticket).
