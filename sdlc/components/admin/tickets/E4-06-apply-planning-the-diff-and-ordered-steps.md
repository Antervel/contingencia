# E4-06: Apply planning: the diff and the ordered steps

**Epic:** E4 (Admin service and interface)
**Layer:** Apply
**Size:** M
**Depends on:** E4-02, E4-04
**Hypotheses covered:** A4 (the ordering rules)

## Context

Changing the system is a sequence of actions across several containers, and **the order matters**. Epic 2 showed it: if a domain's mailboxes exist before the signer knows the domain, mail goes out unsigned or is refused. Epic 1 recorded which reload each kind of change needs. This ticket turns those findings into code, as a **plan**: given the current state and the desired state, produce the ordered list of everything that must happen, **without doing any of it**.

Separating "decide" from "do" has three payoffs. The plan can be **tested exhaustively** with no containers. It can be **shown to the administrator** before anything happens (the preview for destructive actions and for bulk edits). And the execution (E4-07) becomes a simple loop over steps, whose failures are easy to inject and test.

The rules come from documents already written: the **apply sequence tables** in `reference/FORMAT.md` (from E1-09, E1-10, E2-09 and E2-11), the **ordering rules** at the top of that table, and the verification commands recorded in the findings. This ticket **implements them as data and code**, it does not redesign them. Where a rule is missing or unclear, record the question and ask. Do not guess.

## What to do

1. Define the **change set**: the difference between two states, as a list of typed changes:
   - domain added, removed, enabled, disabled;
   - catch-all turned on, turned off, password changed;
   - mailbox added, removed, password changed;
   - settings changed (by kind: `main`'s address, queue lifetime, recipient policy, rate limit, host name);
   - (the selector and the internal domain cannot change after install and are rejected by the state layer, see E4-02 and E4-11).
   A change set is computed from two states in one place, and the bulk operation of E4-02 produces the same kind of list.
2. Define the **plan**: an ordered list of **steps**. Each step has: a name (stable, used in logs, the journal and fault injection), the target (a container or the file store), the action (create key; write generated files; reload service X; restart service X; verify; delete mailbox data; delete key; commit the state), and the data it needs.
3. Implement the **rules that build the plan** from the change set, table-driven from the apply sequence tables, so that adding a row in the table is a small change:
   - **Which files change** for each kind of change: only those files are written, but the **whole set of generated files is staged and compared**, so that an unrelated difference (drift) is also found (this is decided in E4-07; here the plan only lists the files that **should** change).
   - **Which services need a reload or a restart** (the minimal action per service from the reload table of E1-09 and E2-09), and **no reload at all** when nothing the service reads has changed.
   - **Ordering rules**, written as named rules and each covered by a test:
     1. For anything that **adds** capability (a domain, a mailbox, a catch-all): first the **key** (when a new domain), then the **signer** (written and restarted until healthy and verified), then the **mail server and mailbox server files**, so that no mailbox can send before its domain can sign.
     2. For anything that **removes** capability: the reverse. Mailboxes and routing first, then the signer's entry, and **the key files and the stored mail last**, and only after the new state is **committed**.
     3. Reloads happen **after** all the files of a container are in place, and one reload per container per plan.
     4. Verification runs **after all reloads** and covers every change.
     5. The state file is written **last**, as the **commit point** (see E4-07 and E4-09). Mail-data deletion and key deletion come **after** the commit.
   - **Verification steps** for the change set: the list of lookups, authentication tests and component checks that prove each change (the data for E4-08 to execute). The plan lists **what** to verify and the expected result; it does not run it.
4. **No-op detection.** A change set with no changes produces an empty plan, which E4-07 treats as "nothing to do": no reload, no restart, no journal entry beyond a note.
5. **Plan summary for humans.** Produce, from a plan, a short plain-language summary and a structured version: "3 mailboxes will be created, 1 will be deleted (and its stored mail destroyed), the mail server and the mailbox server will be reloaded; no restart; the signer is not affected." The interface uses it for previews. The summary must be **complete about destructive effects**: every deleted mailbox and domain, and the fact that stored mail is destroyed.
6. **Estimated cost.** Each plan includes a count of steps and of verification checks, and a flag for any step that **interrupts service** (a restart of the signer causes the temporary submission failures recorded in Epic 2). The interface may warn about it.
7. **Safety checks at planning time**, each returning a clear error:
   - the plan would delete a domain that still appears in another change in the same set;
   - a domain added and removed in the same set (cancels out, handled by the diff, not an error, but covered by a test);
   - the change set is larger than the limits (E4-02);
   - the removal of the **last** domain or mailbox is allowed (an empty state is valid), but the summary says so.
8. Write the **tests**:
   - **Table tests** that mirror the apply sequence table, one test per row, written from the document (K1 to K5 for the signer, P1 to P10 for the mail server, D1 to D4 for the mailbox server in the numbering of E1-09 and E2-09).
   - **Property tests** for the ordering rules: for any random pair of valid states, the plan satisfies each ordering rule (the key before the signer before the mail files for adds; the reverse for removes; deletion after commit; one reload per container).
   - **Minimality tests:** a password change causes a reload of the mailbox server only, and nothing for the mail server or the signer; a settings change touches only the service that reads that setting.
   - **Completeness tests:** every change in the change set is covered by at least one verification.
   - The summary text is checked against approved snapshots, including the destructive wording.

## Acceptance criteria

- A plan is produced for every kind of change in the apply sequence table, and each matches the table (the test list is traceable row by row to the document).
- The ordering rules hold for at least 5000 random state pairs.
- An empty change set gives an empty plan.
- Every destructive effect appears in the summary. A test fails if a deletion step exists in a plan but is not named in the summary.
- The plan contains **no side effect**: the planning code does not use the control layer, the files, the clock or randomness (checked by the module having no dependency on them).
- Questions about unclear rules, if any, are recorded in `docs/FINDINGS-E4.md` with the answer received.

## How to test

```
cd admin
cargo test apply::plan                  # table tests and properties
cargo test apply::plan::summary         # snapshot tests of the human summary
cargo test apply::plan::order -- --ignored --nocapture   # the 5000-pair run, printed counts
```

## Notes and pitfalls

- If the table in `FORMAT.md` and your plan disagree, the **table** is right until it is changed through the documented process. Fix the code, or propose a change to the document.
- The ordering rules are the product's safety. Every one needs a test that **fails when the rule is broken**. Break each rule deliberately in a throwaway branch and watch the test fail.
- Keep step names stable. They appear in the journal, in logs and in the fault-injection tests, and renaming them later breaks recovery of an old journal.
- The plan must not contain secrets. Passwords and hashes are referenced by the state, not copied into the plan.

## Outputs

`admin/src/apply/plan/`, the tests, the traceability table (document row to test) in `docs/FINDINGS-E4.md`.
