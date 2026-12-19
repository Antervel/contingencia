# E5-14: CI for packaging and the release gates

**Epic:** E5 (Hardening and packaging)
**Size:** M
**Depends on:** E5-08, E5-09 (and it grows with every ticket in the epic)
**Hypotheses covered:** all, as regression protection (P1 to P11, as far as CI can check)

## Context

The earlier epics put the **code and the mail system** under automatic test. This epic adds artifacts that are as important and as easy to break by accident: the **hardening rules**, the **installer scripts**, the **documents** whose examples must match the product, the **release files** and the **upgrade path**. A script edited for convenience that stops checking the clock; a Compose change that publishes an extra port; a document that describes a command that no longer exists. None of those shows up in the existing suite.

This ticket extends the pipeline so that they do. It also makes **the release itself** a tested, repeatable job. Start it early and add a check with each ticket in the epic.

The pipeline cannot do everything: host reboots, power loss, disk-full drills and real firewalls need real machines. Those are covered by the **drills** (E5-12) and the dry-run installs (E5-13), run before each release by a person. This ticket makes that split explicit and **records the manual checks as a release checklist**, so none is forgotten.

## What to do

### Part A: Automated checks

1. **Scripts.** For every script in `install/` and `drills/`: the script linter and a syntax check on each supported shell; a check that each begins with the required usage block; a check that none prints or reads a secret (search for patterns); the dry-run option tests (run each script's dry-run on a clean runner and verify it **changes nothing** by comparing the file system and the container runtime's state before and after).
2. **Installer kit tests on a clean runner** (as far as a hosted runner allows): run `preflight.sh` against a prepared runner with each of its failure conditions that can be simulated (the harness of E5-08); run `install.sh` from the **release bundle** on a clean runner, with the test certificate authority, bringing the stack up to all-healthy; run `verify-install.sh`; run `install.sh` again (idempotence); run `backup.sh` and `restore.sh` and compare the key checksums; run `upgrade.sh` from the previous release's bundle to the new one with a **test migration**; run the rollback. These jobs use the **production definition** with the test overlay, never the prototype files.
3. **Hardening audit.** The audit script (E5-03) runs against the running production definition in CI, and its **deliberate-break tests** run too (each break must make the audit fail). The scenario suite runs **with the hardening applied**.
4. **Compose checks.** The production definition: validates; every image reference is pinned by digest in the release definition; no published port outside the intended three; no prototype-only item (the list from E5-01 step 8); no secret in the rendered configuration (a sentinel test).
5. **Document checks.** Every command block in `docs/` that is marked as runnable is **syntax checked**; every internal link works; the DNS and bulk-format examples match the product's output (the tests from E4-16 and E5-10); every document ends with a checked-version line, and the check **fails when the line is older than the release being made**; the table of variables in the documents matches `install/.env.example` (a script compares the names).
6. **The firewall template test.** In a container or network namespace, load the template and run the outside test script against a published port (as far as a runner permits). If the runner cannot, mark the test **manual** in the release checklist, and record why.
7. **Supply chain checks:** the dependency audit (E4-01); the image bill of materials is produced and stored; the vulnerability scan runs in the mode chosen by the owner (report-only or blocking); the workflow files themselves are checked for unpinned actions and excessive permissions (a small script).
8. **Time budget.** Record the pipeline's total time. Split into stages as in E4-15 (fast on every push; full on `main`; release on a tag), so a push is quick and a release is thorough.

### Part B: The release workflow

9. Complete the workflow from E5-09: on a tag, verify the commit's pipeline and images; re-run the audit and the **full** suite against the exact digests; run the installer kit tests from the **bundle**; build the release files, manifest, checksums, bill of materials and scan report; (optionally sign); publish as release files; and **fail the release if any step fails**. Test the **failure paths**: tag a commit with a failing scenario and confirm no release is created; tag a commit whose image is missing and confirm the release is refused.
10. **Reproducibility check:** run the bundle builder twice from the same manifest and compare the checksums of the resulting contents (the bundle may contain timestamps in the archive; compare the **images and files inside**, and record any non-determinism).
11. **Release checklist** (`docs/RELEASE.md`): what the pipeline proves automatically, and the **manual items** a person completes and signs before announcing a release, each with its evidence: the host-level drills (reboot, power loss, disk full) on the **release candidate**; one fresh dry-run install by a person not on the project; the upgrade from the previous release under traffic; the firewall test on a real host; the restore drill; the documents' checked versions; the security review status (any change since the last sign-off, and the delta review of changes since); the release notes. A release is made **only** when the checklist is complete.

### Part C: Safeguards

12. **Protected main and tags.** Document and, where the repository host allows, configure: the main branch requires the pipeline to pass; release tags can be created only by named people; the registry credentials used by the workflow are scoped to publishing, and a leaked workflow cannot publish arbitrary images (record the permissions and who can change the workflow).
13. **Deliberate breaks.** Show that each of these makes a named check fail, then restore:
    - add a capability to a container in the production definition: the hardening audit fails;
    - publish an extra port: the compose check and the audit fail;
    - remove the dry-run guard from a script: the dry-run test fails;
    - change a record example in a document: the document check fails;
    - change a variable name in the template without the documents: the variable-table check fails;
    - unpin an image: the pinning check fails;
    - make `restore.sh` regenerate a key: the key-checksum test fails;
    - let the upgrade script continue without a backup: the upgrade test fails;
    - tag a release from a commit with a failing stage: the release is refused.

## Acceptance criteria

- The pipeline runs all the checks in Part A, with the stage split recorded and the times known.
- **Each deliberate break** in step 13 makes the named check fail with a readable message, and the pipeline blocks the merge or the release.
- A release is created from a tag through the workflow, with all release files, and a failing stage refuses it.
- The installer kit runs from the bundle on a clean runner through install, verify, backup, restore, upgrade and rollback, and results are green.
- The release checklist exists, lists each manual item with its evidence location, and was completed for the release candidate used in this epic.
- The permissions of the workflow are minimal, and all third-party actions are pinned to commits.
- Failure artifacts (logs, reports, scripts' output) are uploaded when a job fails.

## How to test

```
gh run list --workflow images.yml --limit 5
gh run list --workflow release.yml --limit 5
# Deliberate breaks on a throwaway branch, one at a time
git checkout -b break-cap && edit compose.release.yaml (add a capability) && git push
gh run view --log-failed

# Local equivalents of the main checks
install/audit-hardening.sh
shellcheck install/*.sh drills/*.sh
docs/check-docs.sh                                # link, example and variable-table checks (script built in this ticket)
```

## Notes and pitfalls

- A check that **never fails** protects nothing. Every new check in this ticket is shown failing at least once.
- Do not hide a flaky check by retrying it until green. Fix its waiting logic.
- A hosted runner is not the client's host. Anything that depends on the host kernel, firewall or clock behavior needs the manual checklist, and says so.
- The release job must be **boring**: no clever logic, no network access beyond the registry and release storage, no secrets other than the ones it needs to publish.
- Keep the **documented** checks and the **automated** ones in sync. If a manual item becomes automatable, move it.

## Outputs

The extended workflows, the document-check script, the release checklist in `docs/RELEASE.md`, updated `docs/CICD.md`, evidence in `docs/evidence/E5-14/`.
