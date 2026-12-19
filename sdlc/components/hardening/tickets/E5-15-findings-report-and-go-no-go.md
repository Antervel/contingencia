# E5-15: Findings report and go/no-go

**Epic:** E5 (Hardening and packaging)
**Size:** S
**Depends on:** all other tickets in the epic
**Hypotheses covered:** all (final summary)

## Context

The closing ticket of the epic that makes the product installable and operable. It collects the results into one honest report, brings `technical.md` and the PRD in line with what was built, prepares the inputs for **Epic 6** (the trial with a real `main`, a real terminator, real DNS and real mail providers), and decides whether Epic 6 may start. Epic 6 is the first time the product meets systems it does not control. It should not be spent discovering that a certificate path is wrong, an upgrade loses the queue, or a document is missing a step. Those belong here.

## What to do

1. Complete `docs/FINDINGS-E5.md` with this structure:
   1. **Summary:** five sentences at most. Can a person who has never seen the product install, operate, back up, upgrade and restore it from the documents, and does the mail function survive the failures of a real host?
   2. **Versions:** the release candidate (version, commit, image digests), the host operating systems and runtime versions tested, the tools used for scanning and testing.
   3. **Hypothesis results:** a table of P1 to P11 with the result (PASS, FAIL or CHANGED), a one-sentence explanation and links to evidence.
   4. **Install-time configuration:** the final inventory of variables and the fixed ones (E5-01).
   5. **The production definition:** start order, health checks and what each really tests, restart and stop behavior, limits, ports (E5-02), with the measured cold start times.
   6. **Hardening:** the per-container table, the exceptions with reasons, the image changes, the audit script's coverage (E5-03).
   7. **Mail TLS and port 25:** the settings, the compatibility matrix, the renewal behavior, the protections and the decisions with their risk of losing mail (E5-04).
   8. **Network exposure:** the table, the Docker and firewall finding, the template's result, IPv6 and segmentation decisions (E5-05).
   9. **Backup and restore, disk-full behavior:** the decisions, the drill results, the restore times, the guard thresholds (E5-06).
   10. **Sizing and monitoring:** the formulas, the requirements, the check script's coverage and false-alarm tests (E5-07).
   11. **The installer kit and release process:** the dry-run results table (iterations), the offline result, the upgrade and rollback results, the release workflow (E5-08, E5-09, E5-13, E5-14).
   12. **Runbooks and checklists:** the central claim about `main` and its evidence (E5-10).
   13. **Security review:** the findings table, the fixes, the residual risks, the owner's sign-off (E5-11).
   14. **Drill results:** the table and every deviation with its resolution, with P10 stated plainly (E5-12).
   15. **Changes to other epics' work** made during this epic (status page additions, an `admin` route for the check script, the start-order change for restarts without `admin`, any change to the images), each with the ticket and reason.
   16. **Findings for Epic 6:** what needs the real systems: the real `main` and its protections (the checklist's claim), the real DNS and the effect of the MX records and caching, the real terminator and certificate authority, real mail providers' treatment of the appliance's outgoing mail (SPF, DKIM, DMARC, reputation, reverse DNS), the real client network and firewall, real users and the user guide, real volumes of mail, real clock sources.
   17. **Unexpected findings** and **open questions**.
2. **Update `technical.md`:**
   - section 2 (network and ports): the final exposure, TLS, firewall notes;
   - section 6 (repository layout and volumes): the installer kit, the production definition, the volumes and their backup relevance, the keys volume decision;
   - section 7 (security notes): refer to `docs/SECURITY.md` and summarize the hardening;
   - section 12 (build and publish): the release process, the digests, the bundle, the scan decisions, and the table of assumptions in 12.7 updated with the owner's decisions (the registry, the visibility, the scanning, the offline route);
   - every **(verify)** marker for these topics replaced by the confirmed fact;
   - a pointer to `docs/FINDINGS-E5.md`.
3. **Update the PRD only** where a finding contradicts a requirement or a risk. Candidates: IR-1 to IR-8 (the production definition, the offline route), FR-20 to FR-23, AC-11 and AC-12 (recovery and installation), section 9 (assumptions: the host, the clock, the disk encryption, the registry access), section 10 (risks: the `main` relay protections, backscatter, the header-sender finding, the compromised mailbox signing spam). List every change in the findings document.
4. **Prepare Epic 6's inputs.** Create `epic-6-staging/INPUTS.md` collecting: the release candidate, the installer kit and documents, the runbooks and checklists to be tested for real, the list of things that could **not** be proved in the lab (from step 1.16), the test plan seeds (what to measure against the real `main`: acceptance of relayed mail, the SPF and DKIM and DMARC results at real providers, the queue flush behavior, the real user experience), and the access and permissions the trial will need from the client (a real `main` or a safe equivalent, DNS changes, a certificate, a terminator, a few real users, a window of time, and the people who will take part). Do not write Epic 6 itself.
5. Record the **go/no-go for Epic 6**:
   - **GO:** all hypotheses passed or changed in ways already handled, and the security sign-off is recorded.
   - **GO WITH CHANGES:** a fallback was applied and re-tested, with a list of the changes.
   - **NO-GO:** a fundamental assumption failed with no acceptable fallback, with the options and a recommendation. In particular, **P6, P9, P10 and P11 failing is NO-GO**: they are the product's safety (recovery, upgrade, independence from `admin`, and security).
6. Do a **final clean-checkout run**: build the release from the tag through the workflow, install it on a **new** machine by the **documents only** (a person from the dry runs, or a new one), run the verification, run the whole scenario suite on the test host, run the drills' summary, and record the result and time.
7. Tag the repository `e5-complete`. This is the **release candidate for Epic 6**.

## Acceptance criteria

- `FINDINGS-E5.md` has all seventeen parts, and each hypothesis has a result and linked evidence.
- No **(verify)** marker remains in `technical.md` for anything this epic covered.
- If P6, P9, P10 or P11 did not pass, the go/no-go says **NO-GO** and Epic 6 must not start before the owner decides.
- The security sign-off is recorded.
- `epic-6-staging/INPUTS.md` exists and is complete.
- The final clean-checkout run passes: the release is created by the workflow, installed from the documents, verified, and the suite passes.
- The latest push to `main` has a green pipeline, and the published images carry the commit hash of the `e5-complete` tag.
- A reader who did not do the work can read `FINDINGS-E5.md` alone and understand what is known, what changed, what remains unproved and what to do next.

## How to test

```
git tag v1.0.0-rc1 && git push origin v1.0.0-rc1        # or the agreed candidate tag
gh run list --workflow release.yml --limit 3
# On a new machine: follow docs/INSTALL.md with the downloaded release only
install/verify-install.sh --env /etc/contingency/.env --url https://webmail.example.test
prototype/tests/run-all.sh                              # on the test host
drills/run-all.sh --summary
grep -n "verify" technical.md                           # remaining markers must belong to Epic 6
```

## Notes and pitfalls

- Be explicit about **what the lab cannot prove**. The report's most useful section for Epic 6 is the list of things that were assumed and not tested against real systems.
- A residual risk with no recorded assumption cannot be revisited. Write the assumption each one depends on.
- Do not turn a failed drill into a documentation change if the product could be fixed. Document only what is a true characteristic of mail systems.
- Keep opinions out of the report except in the go/no-go section.
- The candidate tag matters: Epic 6 must test **exactly this release**, not whatever is on `main` by then.

## Outputs

Completed `docs/FINDINGS-E5.md`, updated `technical.md`, possible PRD edits, `epic-6-staging/INPUTS.md`, go/no-go decision, the `e5-complete` tag, and the release candidate.
