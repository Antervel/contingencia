# E4-09: Crash recovery, drift detection and reconciliation

**Epic:** E4 (Admin service and interface)
**Layer:** Apply
**Size:** L
**Depends on:** E4-08
**Hypotheses covered:** A4, A5, A6

## Context

Services get killed: a host reboot in the middle of a change, a container stopped for an upgrade, an out-of-memory kill, a mistaken command. If the admin service dies halfway through an apply, the system may have new files in one container and old files in another, a signer restarted but not verified, a state file that says one thing and a mail server that does another.

The design makes recovery **simple and uniform**, because the **state file is the commit point and the single source of truth**:

> On every start, **reconcile**: render the files from the state file, compare them with the live files, fix any difference, reload what changed, verify, and finish what was pending.

That one procedure covers a crash **before** the commit (the old state wins, so the system returns to the old state: the equivalent of a rollback), a crash **after** the commit (the new state wins, so the pending work is completed), a hand edit of a generated file (drift), and a hand edit of the state file followed by "re-apply". This ticket builds it, proves it by **killing the service at every step**, and adds the protections against the one thing reconcile must never do: touch a long-lived key.

## What to do

### Part A: The journal

1. Write a **journal**: a small, plain-text, append-only file in the data folder that records, for each apply: the identifier, the start time, the summary of the plan, each step as it **starts** and as it **ends**, the commit, the pending deletions, and the final result. Each line is written and **flushed to disk before** the corresponding action begins (write-ahead). It never contains a secret.
2. Keep the **last N apply results** (the epic's open decision, default 20) for display (E4-14), by rotating the file in a controlled, atomic way. A damaged or truncated last line must not prevent starting (the reader ignores an incomplete final line and reports it).
3. Write the journal format into `reference/` or `docs/` as a short specification, since the operator guide refers to it for emergencies.

### Part B: Reconciliation

4. Implement **reconcile**, run **at every start before the interface accepts any change**, and available as the "re-apply" and "repair" action later:
   1. Load and validate the state file. If it is invalid (a hand edit), **refuse to continue**, show the list of problems (E4-02) on the status page and on the login page's banner, **leave everything running as it is**, and do not change any file. The administrator fixes the file and presses re-apply.
   2. Read the journal's last record: if an apply was **incomplete**, note which step it reached and whether the commit happened (the state file's content identifier compared with the journal's "new state" identifier).
   3. Render the full generated set from the state (E4-04) and the **live generated files** and compare them byte for byte.
   4. If there is **no difference**: nothing to write. Still check that the services are running and that the verification of the whole state passes (the structural level).
   5. If there are differences: stage, pre-check, snapshot, swap, reload, verify, exactly like a normal apply (E4-07 and E4-08), with the plan built from "current live files" to "rendered from state". If this reconcile apply fails, **do not roll back to a half state**: report the failure, set the "inconsistent" marker, and keep trying on request.
   6. **Finish the pending deletions** listed in the pending file, applying the safety check (never for a mailbox present in the state).
   7. **Remove leftovers**: staging folders of dead applies, temporary files from interrupted writes.
   8. Record a journal entry "reconciled" with what was found and what was fixed.
5. **Keys during reconcile.** Reconcile **never creates, replaces or deletes** a key. It only **checks**:
   - a domain in the state with **no key folder**: critical condition **"key missing"**, shown on the status page; mail for that domain cannot be signed. The only way out is the explicit action (E4-08 step 8);
   - a key folder with **no domain** in the state: **orphaned key**, shown, never deleted automatically (a human can delete it; or the next removal of that domain does).
6. **Orphaned mail data**: directories in the mail store for mailboxes not present in the state and not in the pending file are **listed** on the status page, **never deleted automatically** (they may be a human's restore). A command in the operator guide lets the administrator delete them deliberately (record the exact steps; they are not a feature of the interface in v1).

### Part C: Drift detection

7. **Periodic drift check** (every few minutes, with a small random offset, and on demand from the status page): compare the rendered set with the live files **without writing anything**, and also check the services' health and the signer's loaded domains. Report: no drift, or the list of files that differ (names only, plus a line-count difference, no content), or the missing files. Drift is **information** and a **warning**: the system continues to run, and the "re-apply" action brings it back to the state.
8. A **mismatch between state and the running services that is not a file difference** (the mail server is running with a setting that differs from the file because someone reloaded it by hand or forgot to reload) is detected by the structural verification and reported as drift.

### Part D: Fault-injection tests

9. Build a **fault-injection harness**: a build of the service for tests only, in which every step boundary of the apply pipeline (each name from the plan, plus the boundaries inside the swap, the commit and the deletions) has a **failpoint** that can make the process **exit at once** (as if killed) when armed. It must be impossible to arm a failpoint in the production build (compile-time condition) and a test verifies that.
10. For **every** failpoint, in a loop generated from the plan's step names:
    - run an apply for a representative change set (add a domain with mailboxes; remove a mailbox; change a password; change settings; remove a domain) on the prototype stack, with the failpoint armed;
    - restart the service (it runs reconcile on start);
    - check the **final result**: the services are consistent with **either** the old state **or** the new state, according to whether the commit happened; the files equal the render of the state file; the verification of the state passes; **key files are unchanged for existing domains**; no staging folder or temporary file is left; pending deletions are done or listed; and a journal entry exists.
    This is the proof of A5. Keep the whole matrix as a permanent test (it may run in the longer pipeline stage).
11. Test **external kills**: `docker kill` of the admin container at random moments during applies (a loop with many iterations on the real stack) and a **stop of the whole host's containers** (`docker compose down` mid-apply, if possible by timing), followed by `up`. After each, the system must reconcile to a consistent state without any manual action.
12. Test **SIGTERM** behavior (the open question from E4-01): `docker stop` during an apply. Decide and record: (a) finish the current step and the apply if it can finish within the grace period, then exit; or (b) exit at the next step boundary and leave the journal for reconcile. Recommendation: **(b) with the journal**, because it has a bounded stop time and recovery is proven. Implement and test.
13. Test the **empty and missing** cases: no state files at all (first run), a state file with zero domains, an empty journal, a journal with a garbage line, a staging folder left from a crash, the config volume freshly created.

## Acceptance criteria

- **A5 PASS:** for **every** failpoint, after a restart, the system ends consistent, either with the old or the new state according to the commit point, with no manual action. The matrix of failpoint and outcome is saved in `docs/evidence/E4-09/`.
- **A6 PASS (with E4-08):** no key file of an existing domain changes in any of those runs.
- A **missing key** and an **orphaned key** and **orphaned mail data** are reported and **never** acted on automatically (tests).
- An **invalid hand-edited state** stops reconcile with a clear list of problems, changes nothing, and does not stop the running mail services.
- Drift is detected for: a changed generated file, a missing generated file, an extra file in a generated folder, and a service running with stale configuration. Each is shown with the files named. No content is shown.
- External kill tests (at least 100 iterations on the real stack, or the number the epic owner agrees) all end consistent.
- The failpoints cannot be armed in the production build (a test that tries fails).
- The journal's format specification exists.
- SIGTERM behavior is recorded and tested.

## How to test

```
cd admin
cargo test apply::journal
cargo test apply::reconcile                       # fake control layer
cargo test --features failpoints apply::kill_matrix            # fake, every failpoint
cargo test --features "failpoints integration" apply::kill_matrix_real -- --nocapture    # real stack
cargo build --release && ! strings target/release/admin | grep -q FAILPOINT              # not in production

# External kills
for i in $(seq 1 100); do
  prototype/tests/helpers/start-apply-in-background.sh
  sleep $(( (RANDOM % 8) / 4 )).$((RANDOM % 9))
  docker kill $(docker compose ps -q admin)
  docker compose start admin
  prototype/tests/helpers/wait-for-reconcile.sh && prototype/tests/helpers/check-consistent.sh || { echo "FAILED at $i"; break; }
done
```

## Notes and pitfalls

- **Reconcile and a normal apply must share one code path** for staging, swapping, reloading and verifying. A separate recovery path that is only used in emergencies is a path that has never been tested.
- The danger of reconcile is that it is **powerful and automatic**. Its three prohibitions are absolute: never create or replace a key, never delete mail data that is not on the pending list, and never change a state file.
- A journal entry written **after** the action it describes is useless for recovery. Test the order by killing between the entry and the action.
- If the state file and the live files disagree **and** the journal says nothing happened, someone changed something by hand. That is drift, not a crash. Report it as such.
- Do not make the interface depend on reconcile having finished in order to show the status page. The page must show "reconciling" and what is known.

## Outputs

`admin/src/apply/journal/`, `reconcile/`, the failpoint harness, the matrix and kill-test evidence in `docs/evidence/E4-09/`, the journal specification, results for A4, A5 and A6.
