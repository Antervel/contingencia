# E4-08: Verification, key creation and mail-data deletion

**Epic:** E4 (Admin service and interface)
**Layer:** Apply
**Size:** L
**Depends on:** E4-07
**Hypotheses covered:** A4, A6, A11

## Context

E4-07 built the frame: stage, swap, reload, roll back. Three pieces are still missing, and each is a place where the product can quietly go wrong:

1. **Verification.** After the services have been reloaded, **prove** the change took effect. Without it, a reload that left old data in memory looks like success.
2. **Key creation.** A new domain needs a DKIM key, created **once**. Creating it a second time by accident invalidates the DNS record the client published, and every outgoing message fails verification until someone notices (Epic 2).
3. **Mail-data deletion.** Removing a mailbox or a domain must also delete the stored mail, **after** the point of no return, never before, and only the exact directories.

This ticket completes the pipeline for these three, including the **commit point**.

## What to do

### Part A: Verification

1. Implement the verification steps listed by the plan (E4-06), using the known commands (E4-05) and the verification commands recorded in the earlier findings (`reference/FORMAT.md` apply sequence). Verify at three levels:
   - **Structure:** the services are running and healthy; the mail server's own configuration check passes; the signer is healthy and **its start-up record lists exactly the domains of the new state** (the check recorded in E2-09).
   - **Lookups:** for every added or changed item, ask the live service and **compare the answer with what the state implies**: the routing for each domain, the recipient copy rule for each mailbox and for each catch-all domain, the mailbox existence, and the sender permission. Comparing is essential: a lookup that returns "something" is not a verification. For **removed** items, the lookup must return **nothing**.
   - **Authentication:** for each mailbox whose password was set or changed, test the **login** against the mailbox server, with the password given on **standard input**, for **both** names (the internal name must **fail** to log in). Also verify, for a removed mailbox, that the login **fails**.
2. **Batching.** Running one command per address is too slow for large changes (PRD risk and epic hypothesis A11). Design the verification to use the commands that accept **several keys at once** (table lookups with several keys, user lookups with several names) so that a change of 1000 mailboxes needs a handful of commands and not thousands. Record what each command accepts, and the measured time at 10, 100 and 1000 mailboxes.
3. **Authentication coverage rule** (the open design point, decided here with the epic owner): authentication tests need the plaintext password, which exists only during the request, and each test costs time. Recommendation: test **every** changed password when 20 or fewer changed, and test a **sample** of 20 plus structural checks for all when more changed, and state the coverage in the result ("verified 20 of 340 changed passwords by login, all 340 structurally"). The administrator sees the coverage. Record the final rule.
4. **The verification must be able to fail.** For each kind of check, write a test with the fake that returns a wrong answer (missing, wrong value, extra) and shows the pipeline treats it as a failure, and a test on the **real stack** with a deliberate break (for example, leave an old table in place while claiming to apply the new one, or point the mail server to the previous generation) and shows the failure is detected and rolled back. Keep these deliberate-break tests permanently.
5. **A failed verification of the previous state during rollback** is a "rollback failed" result (E4-07).

### Part B: Key creation and deletion

6. **Create a key only when the domain's key folder does not exist.** Never overwrite. The procedure, in order:
   1. check that the folder for the domain does not exist in the keys volume (and also that no file with that name exists);
   2. run the key generator in the signer's container (the known command) and capture the private key and the public record from its output;
   3. **check the pair**: the public record must correspond to the private key (the check recorded in E2-03 and E2-09);
   4. write the files into the keys volume with the owner and permissions the specification requires, using a temporary name and an atomic rename, with **no existing file replaced**;
   5. only then reference the key in the signer's configuration (the plan's later steps).
   If any part fails, remove what this step created (only what **this** run created) and fail the apply.
7. The private key must **never** appear in the logs, in the progress structure, in the journal, in the rendered DNS text, or in any response. Test with the leak helper (E4-03) using the key's recognizable header and a fragment of its body.
8. **Missing key for an existing domain** (state says the domain exists, the keys volume does not have its folder): this must **not** cause the service to create a new key silently. It is reported as a **critical condition** (E4-09, E4-14), and a new key is made only through an **explicit administrator action** that warns the DNS record must be updated afterwards (that action is added to the domains page in E4-12; here, provide the operation, require an explicit "confirm replace" argument, and test that it fails without it).
9. **Key deletion** (domain removed): after the commit, delete the domain's key folder, **last**. A failure to delete is a warning (the key remains on disk, harmless but untidy, and listed as orphaned, see E4-09).
10. **Idempotence of keys across applies:** applying the same state any number of times, applying a state with a domain added then removed then added again, and a repair run (E4-09), **never** change the key files of a domain that has existed since the start. Test with checksums of the key files after each sequence.

### Part C: Mail-data deletion and the commit

11. **The commit.** After verification passes, write the new state file (the commit point, using E4-02's safe write), and record it in the journal (E4-09). A failure at this step is a failed apply, **rolled back** (the state file was not replaced, because the safe write is atomic).
12. **After the commit**, delete mailbox data for removed mailboxes and domains, using the fixed helper from E4-05. Delete **only** the directories of mailboxes that the plan lists. Before deleting, check that the mailbox is **really absent** from the committed state (the same check the helper does). The deletion of each mailbox is independent: a failure of one does not stop the others.
13. **Pending deletions list.** Before the commit, write the list of mailbox data that must be deleted after it into a **pending-deletions file** in the data folder (plain text, one line per mailbox, no secrets). After each successful deletion, remove its line. A deletion that fails, or a service killed after the commit, leaves the line in place, and the recovery in E4-09 completes it. A deletion never happens for a mailbox that is **present** in the committed state, even if it appears in the file (a safety check at each deletion).
14. A failure to delete mail data does **not** roll back the apply (the commit is final). The result carries a **warning** listing what was not deleted.
15. When a mailbox is removed and later **re-created with the same address**, the new mailbox must start **empty**. Test: delete, re-create, log in, and confirm there is no old mail. (If the old data was not yet deleted when the new mailbox is created, the apply must complete the pending deletion **before** creating the new mailbox, or refuse. Decide and test.)

## Acceptance criteria

- **A6 PASS:** applying the same state twice, adding then removing then re-adding a domain, and applying after a restart never change the key files of a long-lived domain (checksums unchanged).
- **A4 PASS (with E4-07 and E4-09):** a full apply on the real stack for each kind of change from the apply sequence table ends **verified**, and a deliberately broken apply ends **rolled back and verified**, for at least these breaks: a table not reloaded, a wrong value in a table, a mailbox missing from the user file, a signer that does not load the new domain, a signer that does not start.
- **A11 (part):** verification time at 10, 100 and 1000 mailboxes is recorded, and the verification for 1000 mailboxes uses a small number of commands (record the number).
- The coverage statement appears in the result of every apply.
- The private key and the plaintext passwords never appear anywhere (leak helper passes).
- Deleting a mailbox deletes exactly its directory. Deleting a domain deletes exactly its mailboxes' directories and its key folder. Nothing else changes (compare file lists before and after on the real stack).
- A mailbox deleted and re-created starts empty.
- The pending-deletions file is correct after a deletion failure, and the helper refuses a mailbox that is present in the state.
- Evidence in `docs/evidence/E4-08/`.

## How to test

```
cd admin
cargo test apply::verify                  # fake control layer: right answers pass, wrong answers fail
cargo test apply::keys                    # idempotence, no overwrite, missing key
cargo test apply::delete                  # pending list, safety check

# Real stack
cargo test --features integration apply::verify_real -- --nocapture
cargo test --features integration apply::deliberate_breaks
sha256sum prototype/keys/*/* > /tmp/keys-before
# run add/remove/re-add sequences (test helper)
sha256sum prototype/keys/*/* > /tmp/keys-after ; diff /tmp/keys-before /tmp/keys-after

# Timing at scale
cargo test --release --features integration apply::verify_timing -- --nocapture    # 10 / 100 / 1000
```

## Notes and pitfalls

- A verification that compares "non-empty" answers hides every wrong-value bug. Compare to **the exact expected value**.
- The authentication test gives the password to a command. Use the **standard input** route, and check that the password is not in the container's process list while it runs.
- **The key is created before anything else but only used after the commit-or-rollback frame is in place.** A key created for an apply that then rolls back must be **removed** by that rollback (it was created by this run), and **must not** be left around to be mistaken for a long-lived key. Test it.
- Never delete the keys folder or the mailbox data **before** the commit. Doing so makes a rollback impossible.
- If the helper in `imap` and the safety check in this service disagree, trust the stricter one, and record the discrepancy.

## Outputs

`admin/src/apply/verify/`, `keys/`, `delete/`, the pending-deletions format, the coverage rule, timing in `docs/FINDINGS-E4.md`, evidence in `docs/evidence/E4-08/`, results for A4 (part), A6, A11 (part).
