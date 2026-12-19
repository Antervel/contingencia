# E4-07: Apply execution: staging, swap, reload and rollback

**Epic:** E4 (Admin service and interface)
**Layer:** Apply
**Size:** L
**Depends on:** E4-05, E4-06
**Hypotheses covered:** A4, A7, A11 (part)

## Context

This is the heart of the product's promise: **a change either takes effect and is checked, or it is undone**. It is also where the system is most fragile, because the steps cross containers and can fail in the middle, at the moment the client depends on the backup.

The design, from `technical.md` section 4.4 and from the ordering rules, is:

1. Take a **global lock** so only one apply runs at a time.
2. **Stage** the new files in a separate folder (inside the shared config volume, so the containers can see them for the pre-check), without touching the live files.
3. **Pre-check** the staged files inside the real containers (can the tables be read?).
4. **Snapshot** the live files as the previous generation.
5. **Swap** the files into place, with atomic renames.
6. **Reload** the services in plan order.
7. **Verify** (E4-08).
8. **Commit** by writing the new state file. **This is the commit point**: before it, the old state file describes the system the administrator wants. After it, the new one does.
9. On any failure before the commit: **roll back** the files, reload again, verify the old state, and report.

Making the **state file the commit point** has a useful consequence for recovery (E4-09): if the service is killed anywhere, the state file tells what the administrator's intent was, and re-rendering from it brings the files back to that intent.

This ticket builds steps 1 to 6 and 9 and the framework around them. Verification, key creation and mail deletion are E4-08, and crash recovery is E4-09. All of it is tested with the **fake control layer**, injecting a failure at every step.

## What to do

1. Define the **apply entry point**: given the current state, the desired state and an optional "reason" label, run the pipeline, and return a **result** that is one of:
   - **Applied and verified** (with the list of steps and their durations);
   - **Nothing to do**;
   - **Failed, rolled back and verified** (with the failing step, the error in readable form, and what was restored);
   - **Failed and rollback failed** (the dangerous case: with everything known about the inconsistent state, and the instruction to run **repair**, E4-09);
   - **Refused** (another apply is running, or the pre-conditions failed, such as the Docker socket being unavailable).
2. **The lock.** A single global lock for the whole pipeline. Decide and record what a second request does: wait for a limited time and then be refused as busy, or be refused at once. (Recommendation: wait up to a short limit, then refuse with a clear message, and the interface shows "a change is being applied".) The lock also covers the **repair** and **re-apply** actions. Test that two simultaneous requests are serialized and that neither corrupts the other.
3. **Staging.** Render the new generated set (E4-04) into a staging folder named by a unique apply identifier, inside the config volume, with the permissions the specification requires. The staging folder never contains secrets other than the password hashes that the live files also contain.
4. **Pre-check.** Run the pre-check commands from the apply sequence table **against the staged files** in the containers that read them (for example, look up known keys in the staged tables through the mail server's own lookup tool). A staged file that cannot be read stops the pipeline **before** anything live changed. Which checks exist, and how they point to staged files, comes from `FORMAT.md`; where a check cannot point at a staged path, record it.
5. **Snapshot.** Copy the current live generated files into a "previous" folder, replacing the older snapshot, **before** any swap. Verify the copy (compare checksums). The snapshot is what rollback restores, so it must be complete: every file that the plan will replace or remove.
6. **Swap.** Move each staged file into its live place with an **atomic rename** (staging and live are on the same volume). Files that the new state removes (a domain's files, if any are per-domain in the specification) are removed. Record after **every file** that it was swapped (in the journal, E4-09) so that rollback knows exactly what to restore.
7. **Reload** services in the plan's order, **one at a time**: the signer first when the plan says so (restart, then wait until healthy), then the mailbox server, then the mail server. A reload or restart that fails, times out or leaves the service unhealthy is a failure of the step.
8. **Rollback.** On a failure after the swap began:
   - restore the snapshot files (rename back), in the **reverse order** of the swap;
   - reload the services in the **reverse order** of the plan, restarting the signer again if it was restarted;
   - run a **reduced verification** of the previous state (the services answer, a sample of known lookups returns the old values);
   - report the result, with the failing step and the original error.
   Rollback of a failure **before** the swap is only removal of the staging folder.
9. **Rollback failure.** If any rollback step fails, **do not stop silently**: continue with the remaining rollback steps (best effort), then return the "rollback failed" result and set a **persistent "inconsistent" marker** that the status page shows as a prominent warning until a repair succeeds (E4-09, E4-14).
10. **Timeouts.** Every step has a timeout taken from the plan or the command list. A step that times out is a failed step. The total time of an apply has a limit (record the value, tied to the scale target of the epic).
11. **Progress.** While the pipeline runs, publish its progress (the current step name, the completed steps, the failures) in a small shared status structure that the interface can read by polling (E4-11 to E4-13). This structure holds **no secrets**.
12. **Cleanup.** After the end (success or rollback), delete the staging folder. Keep the previous snapshot until the next apply (it is useful to a human after a problem).
13. **Resource checks before starting**: free disk space for the staging, the Docker socket answering, all required services running. If not, the result is "refused", with the reason.

## Acceptance criteria

- **A4 (part), A7 PASS:** with the fake control layer, a failure injected at **every named step** of a representative plan leads to the correct final result (rolled back, files equal to the snapshot, services reloaded in reverse order), and the state file is **unchanged**. The test enumerates the steps automatically from the plan, so a new step gets tested without writing a new test.
- With a failure injected **during rollback**, the pipeline completes the rest of the rollback, returns "rollback failed", and sets the marker.
- Two simultaneous requests are serialized. The second gets the documented behavior.
- A successful apply on the **real prototype stack** (using the reference state and a small change: add one mailbox) completes, and the rendered files are the ones live. (The verification and the commit are added by E4-08. In this ticket the real-stack test stops at "reloaded".)
- A forced failure on the real stack (an invalid staged file, discovered at the pre-check) leaves the live system **untouched**, shown by comparing checksums of every live file before and after.
- The progress structure shows each step and failure, and contains no secret (leak helper from E4-03).
- The total time of the real-stack apply for a small change is recorded.

## How to test

```
cd admin
cargo test apply::exec                          # fake control layer, every failure point
cargo test apply::exec::rollback
cargo test apply::exec::lock

# Real stack
cargo test --features integration apply::real_small_change -- --nocapture
sha256sum -b prototype/config/postfix/* prototype/config/dovecot/* > /tmp/before
# trigger the failing apply (test helper), then
sha256sum -b prototype/config/postfix/* prototype/config/dovecot/* > /tmp/after
diff /tmp/before /tmp/after                     # empty
```

## Notes and pitfalls

- **The order of rollback is the reverse of the order of apply.** Test it explicitly: a rollback that restores the mail server before the signer is a rollback that sends unsigned mail for a moment.
- A reload that "succeeded" but left the service reading old data is the quiet failure. The verification (E4-08) is what catches it, so this ticket's tests of the reload steps use the fake and the real stack's own checks, not only exit codes.
- Do not write the state file anywhere except the commit step. A "convenient" earlier write destroys the recovery design.
- The staging folder is inside the shared volume that other containers can read. Make sure it never contains anything the live folder would not.
- Never run two applies in the same process without the lock, including from the startup repair. All entry points go through the same function.

## Outputs

`admin/src/apply/exec/` and the fault-injection tests, the progress structure, timing for a small change in `docs/FINDINGS-E4.md`.
