# E5-13: Installation documentation and the dry-run installs

**Epic:** E5 (Hardening and packaging)
**Size:** M
**Depends on:** E5-08, E5-09, E5-10
**Hypotheses covered:** P8

## Context

The installation of this product will be done by someone who has **never seen it**, at a client's site, probably with a deadline, and probably with a security person watching. They will have the release bundle and `docs/INSTALL.md`. If that one document is wrong, unclear or missing a step, the first impression of the product is a failure, and any problem during installation looks like a defect in the product.

Earlier epics produced pieces: the variable template (E5-01), the sizing document (E5-07), the firewall template (E5-05), the TLS procedure (E5-04), the kit (E5-08), the offline bundle (E5-09), the DNS and `main` checklists (E5-10), the webmail installer reference (E3-12) and the operator guide (E4-16). This ticket **assembles them into one guide in the order a person does things**, tests it on machines it was not written on, and prepares the **handover** the client signs.

## What to do

### Part A: Write `docs/INSTALL.md`

1. Structure it **in the order of doing**, each step with: what you are doing and why (one sentence), the exact commands, the **expected result**, and **if it is not what was expected**. Sections:
   1. **Before you start:** what the product is and is not (five lines); what you need to have (the release bundle and checksum file; a host that meets the sizing; the client's contacts for DNS, `main`, the terminator and the firewall; the certificate for the host name; time for the DNS caching to take effect); who must do what, as a **responsibility table** (the installer, the client's DNS person, the client's `main` person, the client's network and terminator person).
   2. **Prepare the host:** the supported system, the container runtime, the time synchronization, the disk layout (a volume location for each of the five volumes), the encryption requirement, the firewall (apply the template, with the safe procedure).
   3. **Prepare the network and DNS (can be done days before):** the address and host name, reverse DNS, the MX records (low priority, added early), the terminator's configuration (the requirements from `WEBMAIL-CONFIG.md`), the checklist for `main`.
   4. **Prepare the certificate** and the renewal hook.
   5. **Verify the bundle** (checksums, signature if used) and **configure** (copy the environment template, fill in each required value, with a table explaining each).
   6. **Run the readiness check** and fix what it reports (a table of messages and what to do).
   7. **Install** (the kit), what it prints, what the one-time setup code is and where to find it.
   8. **First-run setup** in the browser (the fields, the values, the warnings about the fixed ones).
   9. **Add the first domain and a first mailbox**, publish the DNS records, and check them.
   10. **Verify** (the verification script, then the manual checks: send a mail with `main` reachable and see the original at `main`; stop the relay to `main` for the test, if the client permits, and see the copy in webmail; sign-in through the real terminator address).
   11. **Hand over:** the handover checklist (below), the backup setup and a **first backup**, the monitoring connection (the check script), the runbooks' location, and who to contact.
   12. **If something goes wrong:** a troubleshooting table organized by the step, and how to collect the information support needs (a single command that gathers versions, the check output and the last logs **without secrets**: write `install/support-bundle.sh`, read-only, with a list of what it includes, tested with the leak helper).
2. The **handover checklist** as a separate section or file the client signs: the installed version, the digests, the settings (without secrets), the date, the result of the verification, the backup location and the proof of a first backup and a test restore, the monitoring connection, the people who know the administrator password, the DNS records published, the `main` configuration done, and the open items with owners.
3. Each command in the document is **copied from a terminal where it worked**. The document ends with the version and date it was checked against.

### Part B: The dry-run installs

4. **Install A (online):** a person who did **not** write the documents and has **not** worked on the project installs the release on a **new** clean virtual machine, starting only from the bundle (downloaded as a client would) and `INSTALL.md`. An observer (the author) says **nothing** except to record each hesitation, each error, each step that needed outside knowledge, and the time. Include the DNS and certificate steps using the lab's private test authority and test DNS. Stop the observation if the person is stuck for more than a time limit (say 15 minutes), then note the cause, give the minimum hint, and continue.
5. Fix the documents and scripts, and **repeat with a different person and a freshly reset machine** until an installation completes with **no step needing a hint**. Record each iteration in `docs/FINDINGS-E5.md` (a table: iteration, person's background, total time, hesitations, fixes).
6. **Install B (offline):** the same, on a machine with **no network access** except to the lab's fake `main` and a lab client, from the offline bundle.
7. **Install C (restricted outbound):** with the client-style outbound restrictions of E5-05 applied.
8. **Install D (an existing installation):** run the kit on a host that already has an installation, confirm it recognizes it, does nothing destructive, and the guide tells the reader what to do instead (upgrade, restore).
9. **Mistake injection:** in a final run, give the installer a **deliberately flawed** setup (a wrong host name in the certificate, an unreachable `main`, a conflicting port, a wrong group number, a missing DNS record): each should be caught by the readiness check or the verification, with a message that leads to the fix **using the document alone**.
10. **Time budget.** Record the total time of the clean install from the start of the document to a passing verification, excluding DNS caching waits. Compare with an agreed expectation (proposal: under two hours for someone with the prerequisites in hand).

## Acceptance criteria

- **P8 PASS (documents):** a person unfamiliar with the project completes install A and install B on clean machines using only the bundle and the documents, **with no hint needed in the final run**, and passes `verify-install.sh`.
- Installs C and D behave as described. The mistake injection is caught each time, with a message that leads to the fix.
- `docs/INSTALL.md` has all twelve sections, every command was run, and the checked version and date are stated.
- The support bundle script exists, is read-only, and contains **no secret** (leak helper), and its contents are documented.
- The handover checklist exists and was filled in for the lab installation as an example.
- The iteration table, with the final run's time, is recorded.
- Evidence in `docs/evidence/E5-13/` (the observer's notes, timings).

## How to test

```
# On a new VM, from the snapshot "clean-os"
# The installer follows docs/INSTALL.md from the first line; the observer records
install/support-bundle.sh --out /tmp/support.tar.gz        # check contents
tar -tzf /tmp/support.tar.gz ; tar -xzOf /tmp/support.tar.gz | grep -F -f /tmp/sentinels.txt     # nothing
```

## Notes and pitfalls

- The author of a document cannot test it. They know what they meant. Use a different person for each iteration, and a **fresh** machine (a reused machine hides steps).
- An observer who helps spoils the test. Record, and do not help, until the time limit.
- A step that works only because of something installed earlier on the lab machine is the usual hidden dependency. The clean snapshot is what exposes it.
- A document describing the lab's private authority and test DNS needs a clear marker where the client's real equivalents replace them.
- Do not hide problems in notes. If the install needed a workaround, it needs a fix.

## Outputs

`docs/INSTALL.md`, the handover checklist, `install/support-bundle.sh`, the iteration table, evidence in `docs/evidence/E5-13/`, results for P8.
