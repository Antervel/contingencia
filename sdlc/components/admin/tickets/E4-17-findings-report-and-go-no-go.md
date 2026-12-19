# E4-17: Findings report and go/no-go

**Epic:** E4 (Admin service and interface)
**Layer:** Integration
**Size:** S
**Depends on:** all other tickets in the epic
**Hypotheses covered:** all (final summary)

## Context

The closing ticket of the largest epic. It turns sixteen tickets into one honest report, brings `technical.md` and the other planning documents in line with what was built, prepares the inputs for Epic 5 (hardening and packaging), and decides whether Epic 5 may start. After this epic the product is functionally complete. Epic 5 turns it into something that can be **installed and operated**, and Epic 6 proves it with a real `main`.

## What to do

1. Complete `docs/FINDINGS-E4.md` with this structure:
   1. **Summary:** five sentences at most. Can an administrator run the appliance entirely from the interface, and does a failed change always end in a known, consistent state?
   2. **Versions:** the Rust toolchain, every dependency of the service with its version (from the lock file), the base images, the Docker API version used.
   3. **Hypothesis results:** a table of A1 to A11 with the result (PASS, FAIL or CHANGED), a one-sentence explanation and links to evidence.
   4. **Decisions made in the epic,** each with the reason: the comment-preservation decision (E4-02), password rules and Unicode finding (E4-03), how settings reach the services (E4-04), the helper scripts added to other images (E4-05), the lock behavior (E4-07), the verification coverage rule (E4-08), the SIGTERM behavior (E4-09), the setup-code and secret-file design (E4-11), the "delete by default" mode of the bulk edit (E4-13), no restart buttons (E4-14), the journal size.
   5. **Changes to other images and to the formats** made during the epic (helper scripts in `imap` and `dkim`, any change to `reference/FORMAT.md`), each with the ticket and the reason.
   6. **Timings and scale:** the stage timings for 10, 100 and 1000 mailboxes, the incremental operation times, the memory and CPU of the service, the pipeline time.
   7. **Security results:** route enumeration, injection suite, leak search, the dependency audit, the exposure of the Docker socket and its mitigations, and every residual risk with its owner.
   8. **Recovery results:** the failpoint matrix and the external kill results, summarized, and what the service refuses to do automatically (keys, mail data).
   9. **The interface:** the list of pages and actions as built, with anything in the PRD that is **not** covered (and why), for example the DNS check button, an apply history beyond the last N, the download of the state.
   10. **Findings for Epic 5** (hardening and packaging): the facts it needs, such as the Docker socket group number and how the installer finds it; the internal interface to bind; the start-up order and health checks; the install-time variables (`L`, the initial password secret, the project name); the volumes and their backup advice; resource sizing from the scale test; the logs; the one-time setup code behavior.
   11. **Findings for Epic 6** (integration and staging trial): what needs a real `main`, a real terminator and a real DNS to be proved.
   12. **Unexpected findings** and **open questions**.
2. **Update `technical.md`:**
   - section 4 (the admin service): the crates actually used (final list from `DEPENDENCIES.md`), the state files and their final form, the apply pipeline as built (including the commit point, the journal, reconcile and the verification coverage rule), and the status page;
   - sections 6 and 7: the helper scripts, the Docker socket handling, the security measures of the service itself;
   - section 12: `admin` in the build pipeline;
   - every **(verify)** marker for the admin service replaced with the confirmed fact;
   - a pointer to `docs/FINDINGS-E4.md`.
3. **Update the PRD only** where a finding contradicts a requirement or a risk. Candidates: FR-13a (verification and rollback and its coverage rule), FR-10 (bulk edit and its modes), FR-19 (the status page's content), FR-22 (login throttling of the admin interface), IR-2 (the setup code and the initial password secret). List every PRD change in the findings document.
4. **Prepare Epic 5's inputs.** Create `epic-5-hardening/INPUTS.md` that collects in one place what Epic 5 needs from Epics 1 to 4: the Compose files, the variables and their defaults, the volumes and what to back up, the ports and who may reach them, the health checks of every container, the start-up order, the install-time settings, the operator guide and the installer references (`docs/WEBMAIL-CONFIG.md`), the resource sizing, the known limits, and the open items from step 1.10. Do not write Epic 5 itself.
5. Record the **go/no-go for Epic 5**:
   - **GO:** all hypotheses passed or changed in ways already handled.
   - **GO WITH CHANGES:** a fallback was applied and re-tested, with a list of the changes.
   - **NO-GO:** a fundamental assumption failed with no acceptable fallback, with the options and a recommendation. In particular, **A4, A5, A6 and A9 failing is NO-GO**: they are the product's safety.
6. Do a **clean-checkout run**: clone the repository fresh, follow only the README, the installer reference and the operator guide, start the published images from empty, complete the first-run setup, add a domain and mailboxes, run the whole suite (01 to 97) and record the result and time.
7. Tag the repository `e4-complete`.

## Acceptance criteria

- `FINDINGS-E4.md` has all twelve parts, and each hypothesis has a result and linked evidence.
- No **(verify)** marker remains in `technical.md` for anything this epic covered.
- If A4, A5, A6 or A9 did not pass, the go/no-go says **NO-GO** and Epic 5 must not start before the epic owner decides.
- The go/no-go decision is written, and if it is not GO, the reasons and options are explicit.
- `epic-5-hardening/INPUTS.md` exists and a reader can find every file, variable and procedure from it.
- The clean-checkout run passes the whole suite.
- The latest push to `main` has a green pipeline, and the published images carry the commit hash of the `e4-complete` tag.
- A reader who did not do the work can read `FINDINGS-E4.md` alone and understand what is known, what changed and what to do next.

## How to test

```
git clone <repo> /tmp/e4-check && cd /tmp/e4-check
CONTINGENCY_TAG=<e4-complete commit hash> docker compose -f compose.release.yaml up -d
docker compose logs admin | grep -i "setup code"
# complete the first-run setup and the operator guide's first tasks in a browser
docker compose --profile test up -d --build
prototype/tests/run-all.sh                       # 01 to 97
grep -n "verify" technical.md                    # remaining markers must belong to later epics
gh run list --workflow images.yml --limit 3
```

## Notes and pitfalls

- Be honest about partial results. "Verified by the fake control layer" is not "verified on the real stack". Say which.
- A finding that changes the design (the commit point, the verification coverage, the bulk edit modes, the helper scripts) belongs in the **summary**, not only in the details.
- Keep opinions out of the report except in the go/no-go section.
- The residual security risks (a service with the Docker socket, plain HTTP, no spam filter) were accepted by the owner for a sealed environment. List them **plainly**, with the assumption each one rests on, so that if the environment is ever less sealed than assumed, someone can see what changes.

## Outputs

Completed `docs/FINDINGS-E4.md`, updated `technical.md`, possible PRD edits, `epic-5-hardening/INPUTS.md`, go/no-go decision, the `e4-complete` tag.
