# E4-03: Password hashing and secret handling

**Epic:** E4 (Admin service and interface)
**Layer:** Core
**Size:** M
**Depends on:** E4-02
**Hypotheses covered:** A2

## Context

Passwords are the most sensitive data the service touches. They travel from the browser to the service, are turned into **hashes** that Dovecot can verify, and are never kept. The PRD says it plainly (FR-21): passwords are never stored in readable form.

There are two different jobs:

1. **Mailbox passwords.** The hash is written into the Dovecot user file (and into `mail.toml`) and must be **accepted by Dovecot**. The scheme was fixed in Epic 1: SHA-512 crypt.
2. **The administrator's own password.** Only this service ever checks it, so it can use a stronger, slower scheme (the design names Argon2).

This ticket delivers both, and the discipline around plaintext: a type for secrets that cannot be printed or logged by accident, and tests that look for leaks.

## What to do

### Part A: Mailbox password hashes

1. Implement hashing of a mailbox password into the **exact format** that Dovecot reads in the passwd-file (the scheme prefix and the layout recorded in `reference/FORMAT.md` and `reference/generated/dovecot/users`). Use a fresh random **salt** for each hash, from the system's secure random source.
2. Decide the **cost** parameter (the number of rounds) and record the reason. Measure the time for one hash and for 1000 hashes on the machine class the client will use. A bulk edit of 1000 mailboxes must not freeze the service: run hashing so that it does not block the web server's other requests (record how).
3. **Compatibility test against the real Dovecot.** For a list of passwords, generate the hash with our code, put it into a user file used by a running `imap` container (using the prototype stack), and run the authentication check inside the container. Every password must authenticate, and a **wrong** password must fail. The list must include: an ordinary password; one of 1 character and one of 200 characters; one with spaces; with a colon, a dollar sign, quotes, a backslash, a percent sign and a hash sign; with accented letters and non-Latin letters and an emoji (**UTF-8**); one made of only digits; one that starts or ends with a space; and the empty password (which must be **rejected by the service's rules** before it gets here).
4. **Unicode normal forms.** The same accented character can be typed as one code point or as a base letter plus a combining mark, and some keyboards and devices produce the second form. If a user's password is set in one form and typed in the other, login fails with no visible reason. Test both forms through the real chain: set the password through our code, then log in through webmail with each form. Record the result and decide whether to normalize passwords to one form when setting them (and note that a login from webmail would then also need that form, which the webmail cannot normalize). Record the decision and, if no normalization is done, write the plain warning for the operator guide.
5. Implement the **password rules** chosen by the epic owner (minimum length; maximum length that Dovecot, webmail and the hash accept, with the limit documented; no line breaks or control characters; no leading or trailing spaces unless the tests above show that they work). Return **specific** messages ("too short: at least 10 characters").
6. Implement a **generator** of random passwords for the interface's "generate" button: a fixed length, from a documented set of characters that avoids look-alike characters, using the secure random source. Test that no two generated passwords repeat in 100,000 runs and that the distribution of characters is plausible.

### Part B: The administrator's password

7. Hash the admin password with **Argon2** (the id variant), with parameters chosen for the container (memory, passes, parallelism), and record them and the reason. The login must take a **noticeable but short** time (target: between 100 and 500 milliseconds on the client's machine class), so that guessing is slow without annoying the administrator. Measure and record.
8. Verification must be **constant-time with respect to the hash** (use the library's verify function, never compare strings yourself), and the login for an **unknown user** must take the same time as a wrong password (there is one administrator, but the form must not reveal timing differences if an unexpected name is given; verify against a dummy hash).
9. The stored form of the admin hash lives in `settings.toml`. Confirm that **changing the parameters later** is possible: a hash made with old parameters still verifies, and is **re-hashed** with the current parameters at the next successful login.

### Part C: Secrets in memory and in output

10. Create one type for **plaintext secrets** that:
    - cannot be printed with either of the normal formatting methods (it prints a fixed placeholder),
    - cannot be serialized to any text format (compile-time failure if someone tries),
    - **overwrites its memory** when it goes out of scope,
    - can be passed to the hashing functions and to the control layer's standard-input channel (E4-05), and nowhere else.
    Add the dependency that provides memory wiping, with its line in `DEPENDENCIES.md`.
11. Add a **leak test helper** used here and by E4-15: it runs a scenario with a **sentinel password** that has a unique recognizable form, then searches for the sentinel in: the service's logs, every file under the data folders, the generated files (the hashes may appear, the plaintext may not), the journal and backup files (E4-07, E4-09), all HTTP responses seen, and the error messages. Any occurrence fails the test.
12. Make sure **no function that handles a secret has a name or signature that suggests printing** (a code review rule recorded in the epic's conventions), and add a lint-style test that fails if the logging macros are used with a secret type.

## Acceptance criteria

- **A2 PASS:** every password in the compatibility list (step 3) authenticates through the real Dovecot when hashed by our code, and the wrong-password cases fail. Evidence in `docs/evidence/E4-03/`.
- The Unicode normal-form behavior is recorded with evidence, and the decision is written down.
- Hash timing is recorded: mailbox hash time (one and 1000) and Argon2 login time, with the machine class used.
- Argon2 verification works for an old-parameter hash and triggers a re-hash.
- The secret type cannot be printed or serialized (shown by tests, including a test that is expected not to compile, using the technique the test framework provides).
- The leak test helper exists and passes on the code of this ticket and its fixtures.
- The generator tests pass.

## How to test

```
cd admin && cargo test secrets::

# Compatibility with Dovecot (requires the prototype stack running)
cargo test --features integration secrets::dovecot_compat -- --nocapture
#   internally: writes a users file into the imap container's config folder, reloads, then runs
#   doveadm auth test <user> for each password (the password is given to the command through its standard input)

# Timing
cargo test --release secrets::timing -- --nocapture

# Leak helper self-check: the helper must FAIL when a sentinel is deliberately printed
cargo test secrets::leak_helper_detects_leak
```

## Notes and pitfalls

- **Never test compatibility with only easy passwords.** The failures are always in the unusual ones: a dollar sign in the plaintext, a non-ASCII character, a very long password.
- A password given to a command as an **argument** is visible in the process list inside the container. Always use standard input (see E4-05). If the Dovecot check tool cannot read it from standard input, record what it does instead and what the exposure is.
- Do not log "password changed for X" with the **new** value, nor "wrong password for X with value Y". Logs say what happened, never the value.
- If the hash library and Dovecot disagree on some password, **do not** work around it by restricting passwords silently. Find the reason, then either fix it or apply fallback F1 (hash with Dovecot's own tool) and record it.
- Salts must come from a secure source, not from a clock or a counter. A test that two hashes of the same password differ is part of the suite.

## Outputs

`admin/src/secrets/`, compatibility evidence in `docs/evidence/E4-03/`, timing and parameter decisions in `docs/FINDINGS-E4.md`, the leak test helper, results for A2.
