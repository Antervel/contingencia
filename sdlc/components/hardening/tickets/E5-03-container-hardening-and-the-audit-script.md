# E5-03: Container hardening and the audit script

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-02
**Hypotheses covered:** P3

## Context

By default, a container runs with more privileges than almost any of our five needs: a broad set of Linux capabilities, the ability to gain new privileges, a writable file system, and no limit on processes. Hardening means giving each container **only what it measurably needs**, and proving that nothing breaks.

The principle is **start from nothing and add back**: drop every capability, make the file system read-only, forbid new privileges, and add only what the container fails without, each with a written reason. The result is recorded in `docs/HARDENING.md`, and an **audit script** checks the running stack against it, so a future change cannot quietly undo it.

Two containers are special and the document must say so plainly: `admin` holds the Docker socket (effectively root on the host, so its hardening is defense in depth only), and `mta` and `imap` start as root to bind ports and open mail files before dropping privileges (normal for these services).

## What to do

### Part A: Find the minimum

For **each** of the five containers, work through these steps and record the result in a table in `docs/HARDENING.md`:

1. **Capabilities.** Set the container to drop all capabilities. Run the start-up, the health check, the whole scenario suite and the drills. For each failure, find the **specific capability** the operation needs (from the error and the documentation), add only that one back, and write the reason (which operation, which service, which message). Expected candidates: changing file ownership, switching users, binding low ports (check whether the container's own default already allows it), reading files regardless of permissions for the mailbox server's housekeeping. Do not add back "to be safe". Record the final list and the number of capabilities removed.
2. **No new privileges.** Set the option that forbids gaining privileges through set-user-ID programs. Test. Some mail software uses privileged helper programs; record any that fail and whether the option must be left off for that container (and why).
3. **Read-only root file system.** Make the container's root file system read-only, with **named temporary file systems** for the folders that must be writable (temporary files, run folders, spool areas that are not volumes). Find them by running and reading the errors. Record each writable path and why. The webmail image and the mail server will need several. `admin` needs few. Where a read-only root is **not feasible**, record the reason and the compensating control, and the audit expects the exception.
4. **Users.** Confirm which user each long-running process runs as, and that no process that serves network requests runs as root after start-up (record the exceptions: the master processes of the mail and mailbox servers).
5. **Process and file limits.** Set a limit on the number of processes (against runaway forks) and check the open-file limit is adequate for the mail and mailbox servers under the scale test of Epic 4.
6. **Mounts.** List every mount of every container. Confirm: read-only wherever possible; the config volume read-only everywhere except `admin`; the keys volume mounted only into `dkim` (read-only) and `admin`; the Docker socket only in `admin`; **no** host path mounted except the certificate and the secret files (read-only), the socket, and the data volumes. No mount of the host's root or of sensitive host folders.
7. **Security profiles.** Confirm the default system call filter and the default mandatory access profile of the host (where present) are **not disabled**. No container runs privileged, shares the host's process space, or uses the host network.
8. **Devices and extra privileges.** None.
9. **Environment.** Print each container's environment and confirm no secret and no unneeded variable (cross-check with E5-01).

### Part B: Images

10. **Contents.** For each image we build: list the installed packages and remove what is not needed (compilers, package managers where possible, editors, network tools beyond what the health checks and the helper scripts use). Keep what the operator guide's emergency chapter needs, and record the trade-off (a minimal image is harder to debug). Record the final size of each image.
11. **Updates.** The images are rebuilt on every push (E1-13), so security updates of the base arrive with the next build. Record how the project learns that the **base image** has a security fix, and the maximum age of a release's base image before a rebuild is required (proposal for the owner).
12. **Software bill of materials and scanning.** Generate a list of the contents of each image as part of the build (a standard format, stored with the release). Add a **vulnerability scan** of the images to the pipeline in a **report-only** mode, and record its results in this ticket. Whether a finding **blocks** a release is the owner's decision (open decisions of the epic); implement the switch, default to report-only, and record the current findings and which are accepted and why.

### Part C: The audit script

13. Write `install/audit-hardening.sh`: it inspects the **running** stack (through the container runtime's inspection output) and checks every rule from `docs/HARDENING.md`: the capability set of each container equals the documented set; the privilege flag; the read-only root and the writable paths; the user; the limits; the mounts (the exact list); the published ports; privileged mode, host network and host process space absent; the Docker socket only in `admin`; the log limits; the restart policy; the image references pinned; and no extra containers in the project. It prints PASS or FAIL per rule, names the container, and exits non-zero on any failure. Documented **exceptions** are expected and checked as exceptions (so removing an exception is also detected).
14. Test the script by **breaking each rule** (add a capability, remove the read-only flag, mount an extra folder, publish an extra port, mount the socket into another container, use an unpinned tag) and showing it fails with the right message. Keep these as permanent tests (E5-14 runs them).
15. Run the **whole scenario suite and the failure drills** (E5-12 as it becomes available) with all hardening applied, and fix what breaks (by adding back only what is required, with the reason).

## Acceptance criteria

- **P3 PASS:** every container runs with the documented minimal capability set, no new privileges (except documented exceptions), a read-only root file system with the documented writable paths (except documented exceptions), limited processes and the documented mounts. **The whole scenario suite (01 to 97) passes with all of it applied.**
- Every capability, every writable path and every exception has a written reason in `docs/HARDENING.md`.
- The audit script passes on the running stack and **fails for each deliberate break** in step 14.
- Image contents were reduced, and the sizes and the removed items are recorded.
- A bill of materials exists for each image and is stored with the release.
- The scan results and the accepted findings are recorded. The blocking switch exists and is set to report-only unless the owner has decided otherwise.
- No container runs privileged, with the host network or with extra devices.

## How to test

```
docker compose --env-file /tmp/test.env -f compose.release.yaml up -d
install/audit-hardening.sh                          # all PASS, exit 0
docker inspect --format '{{.Name}} caps_drop={{.HostConfig.CapDrop}} caps_add={{.HostConfig.CapAdd}} ro={{.HostConfig.ReadonlyRootfs}} sec={{.HostConfig.SecurityOpt}}' $(docker compose ps -q)

# Run the scenarios against the hardened stack (test host with the test overlay)
prototype/tests/run-all.sh

# Deliberate break
# edit the compose override: add a capability to webmail
install/audit-hardening.sh ; echo "exit: $?"       # non-zero, names the container and rule
```

## Notes and pitfalls

- **Hardening that was only tested at start-up is not tested.** The faults show up at the first log rotation, the first queue cleanup, the first certificate reload, the first upgrade. Run the full suite and the drills.
- An unnecessary capability added "because the error went away" is the easiest way to undo the whole exercise. For each one added, name the exact operation.
- A read-only root file system with a **writable temporary area that is a volume** is not read-only in effect. Use temporary file systems in memory for the scratch paths, and size them.
- Do not try to harden `admin` into safety. Its socket access defeats the purpose. State it in the document and in the security review, and rely on the controls around it (input validation, the fixed command list, the internal network).
- The audit script must itself be harmless: read-only, no changes, no secrets in its output.

## Outputs

`docs/HARDENING.md` (the rules, the per-container table, the exceptions), the hardening settings in the Compose definition, `install/audit-hardening.sh` and its tests, image changes, SBOM and scan results, evidence in `docs/evidence/E5-03/`, results for P3.
