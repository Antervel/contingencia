# E4-02: State model, validation and safe file handling

**Epic:** E4 (Admin service and interface)
**Layer:** Core
**Size:** L
**Depends on:** E4-01
**Hypotheses covered:** supports A4, A5, A6

## Context

The two state files, `settings.toml` and `mail.toml`, are the **source of truth** of the entire appliance (`technical.md` 4.3). Everything else is generated from them. They must be plain text that an administrator can read and, in an emergency, edit by hand. That promise creates two obligations:

1. **Whatever is written must be valid.** The service must be impossible to drive into writing a state that breaks the mail system, however odd the input.
2. **Whatever a human wrote must be checked.** A hand-edited file may contain mistakes, and the service must report them clearly (all of them, with line numbers) instead of crashing, ignoring them, or half-loading.

This ticket builds the state model as **pure code**: types that cannot hold an invalid value, validation, reading, writing, and the operations that change a state. Nothing here touches Docker or the network.

The structure and names of both files are fixed by `reference/state/settings.example.toml`, `reference/state/mail.example.toml` and the rules in `reference/FORMAT.md`. This ticket **follows them exactly** and does not invent fields.

## What to do

### Part A: The model

1. Define the state as typed values. Wherever a string has rules, use a **dedicated type that can only be built through validation** (a "parse, don't validate" style), so that code elsewhere cannot pass an unchecked name by mistake:
   - domain name;
   - mailbox local part;
   - full mailbox address;
   - DKIM selector;
   - host name or address for `main`;
   - a password hash (opaque, never displayed);
   - positive numbers with their ranges (queue lifetime in days, rate limit per second).
2. Implement the rules from `FORMAT.md` for every type. At minimum (check the document for the exact rules, and **tests are written from the document, not from this list**):
   - domain names are lowercase, built from labels of letters, digits and hyphens, with no leading or trailing hyphen in a label, label and total length limits, at least two labels, and **ASCII only** (an internationalized name must be given in its ASCII form; the error message says so);
   - local parts allow a documented set of characters, **never contain `^`**, never start or end with a dot, have a length limit, and the reserved local part used for the catch-all (`_catchall`) cannot be chosen by an administrator for an ordinary mailbox;
   - **no domain may equal `L`**, end with `.invalid`, or equal the appliance's own host name;
   - addresses are stored **lowercase**, uniqueness is case-insensitive;
   - the selector follows the DNS label rules recorded in Epic 2;
   - no control characters or line breaks in any value, anywhere.
3. Define the structures: `Settings` and `Mail` (with `Domain` and `Mailbox`, as in the reference files), and the catch-all as part of its domain (with its own password hash). Include a **schema version** field so that a later version of the product can migrate files, and make the loader **refuse a version it does not know**, with a clear message.
4. Define the **invariants of a whole state** and check them as a unit: no duplicate domain, no duplicate mailbox in a domain, the catch-all is only present when enabled, the number of domains and mailboxes is within the limits chosen for the epic (see the open decisions), the selector is set, and so on.

### Part B: Reading

5. Reading a file returns either a valid state or a **list of all problems** found, each with: the file, the line (and column where possible), what is wrong, and what is allowed. Unknown fields are errors (a typo in a field name must not silently disappear). Duplicate keys and wrong types are errors. Missing required fields are errors.
6. Reading is **tolerant of harmless variations a human may introduce**: comments, blank lines, different spacing, quoting styles, ordering of entries, and upper-case letters in addresses and domains (normalized to lowercase, and reported as a notice, not an error). It is **strict** about everything that changes meaning.
7. Decide, test and record whether the service **preserves comments** of a hand-edited file when it rewrites it, or rewrites the file entirely in the canonical form with a fixed header comment that explains this. Recommendation: rewrite fully and deterministically (simpler, and the output is identical for equal states, which the renderers' tests rely on), and put a header comment in each file stating that comments are not preserved. Record the decision.

### Part C: Writing

8. Writing a state file is **safe**:
   - the content is **canonical and deterministic**: domains sorted by name, mailboxes sorted by local part, fixed field order, fixed formatting, a fixed header comment, no timestamps;
   - written to a temporary file in the **same folder**, flushed to disk, renamed over the old file, and the folder flushed, so a crash leaves either the complete old file or the complete new one, never a partial one;
   - permissions set to owner-only (the files contain password hashes);
   - the previous version is kept as a backup file next to it (one generation, overwritten at each write) so a human has something to go back to.
9. Make writing **impossible for an invalid state**: the write function accepts only a state that passed validation.

### Part D: Operations

10. Implement the operations that change a state as **pure functions** that take a state and return a new state or an error, never modifying in place:
    - add a domain (with the catch-all optionally enabled and its password hash);
    - remove a domain (with all its mailboxes);
    - enable or disable a domain;
    - enable or disable the catch-all, and change its password;
    - add a mailbox, change a mailbox's password hash, remove a mailbox;
    - apply a **desired list** for a domain (the bulk operation of PRD FR-10): given the list of addresses with optional new password hashes, produce the new state **and a description of the difference** (created, password changed, removed, unchanged);
    - change settings.
    Each operation reports a precise error for each failure (domain exists, mailbox exists, domain not found, limits exceeded).
11. Provide a **state version identifier** (a hash of the canonical content), used later by the interface to detect that the state changed between a preview and its confirmation (E4-13).

## Acceptance criteria

- The reference example files **load without problems** and write back to **byte-identical** files (the canonical form). If the reference files are not in canonical form, record the difference and agree a change to `reference/FORMAT.md` with the epic owner before continuing, because the renderers' tests depend on it.
- Loading, saving and loading again gives an equal state, for all fixtures and for generated random states (property tests: the generators produce only valid states, and the round trip never changes them).
- A set of at least **40 invalid inputs** (the list below, extended) is rejected, and each gives a readable message with the right line number. Nothing panics on any input, including arbitrary strings and bytes (property test with arbitrary text).
- Writing is crash-safe: a test that stops the write halfway (by injecting a failure after the temporary file is written, and before the rename) leaves the old file intact and removes or ignores the temporary file on the next start.
- Operations never change their input. The bulk operation returns a difference that exactly matches the change in state.
- The state version identifier changes with any change in content and is the same for equal content in any insertion order.

Invalid inputs that must be covered: empty and overlong domain names; uppercase; leading, trailing and doubled dots and hyphens; labels over 63 characters; a single label; spaces and tabs; control characters and line breaks; a domain with a path (`a.test/../b`); `a.test;x`; `$(cmd).test`; Unicode names and look-alike characters; a domain equal to `L`; a domain ending in `.invalid`; a local part with `^`, `@`, spaces, quotes, a leading dot, a double dot, over the length limit; the reserved local part; duplicate addresses differing only by case; a selector with a dot or an underscore at the start; queue lifetime zero, negative, absurdly large; rate limit zero or negative; an unknown schema version; an unknown field; a duplicate key; a wrong type; a missing required field; a truncated file; a file with a byte-order mark; a file with Windows line endings.

## How to test

```
cd admin
cargo test state::               # unit and property tests
cargo test state::fixtures       # the reference files and the invalid-input table
# Crash-safety test (the test harness injects the failure)
cargo test state::write_crash
# Manual check against the reference
cargo run --bin check-state -- ../reference/state/mail.example.toml    # small helper binary that prints problems or "ok"
diff <(cargo run --bin canon-state -- ../reference/state/mail.example.toml) ../reference/state/mail.example.toml
```

## Notes and pitfalls

- The invalid-input table is the most valuable test in this ticket. Write it **first**, from `FORMAT.md`, then the code.
- A value that is valid for TOML but dangerous downstream (for example a local part with a colon or a space) must be stopped here. Later layers **trust** the types.
- Do not add "helpful" automatic fixes (such as trimming spaces or stripping `^`). Reject, with a message, or normalize only what the specification names (lowercasing).
- Keep the two small helper binaries (`check-state`, `canon-state`) out of the production image. They are tools for tests and for the operator guide's emergency chapter; decide whether they ship (record it).

## Outputs

`admin/src/state/`, the fixtures and the invalid-input table, the helper binaries, notes on the comment-preservation decision in `docs/FINDINGS-E4.md`.
