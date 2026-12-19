# E4-04: Renderers and snapshot tests against the reference files

**Epic:** E4 (Admin service and interface)
**Layer:** Core
**Size:** L
**Depends on:** E4-02
**Hypotheses covered:** A1

## Context

The reference files in `reference/generated/` are the **contract** between the earlier epics and this one. They are the files that were proved to work in the real containers: the Postfix tables, the Dovecot user file, the signer's configuration, and the DNS texts shown to the administrator. The renderers turn a state into exactly those files.

"Exactly" means **byte for byte**, including the header comments, the ordering, the line endings and the final newline. A renderer that produces something that merely looks equivalent is wrong, because the proof of working was made on the reference and not on the lookalike. The snapshot tests make this check automatic and permanent.

The renderers are **pure functions**: they take a state (and, where needed, the public key information of the domains) and return a set of files. They do no reading, no writing, no Docker calls, no clock, and no randomness.

## What to do

1. Define the output type: a **rendered set** is a collection of files, each with its **relative path**, its **content** (bytes), the **owner group and permissions** it needs (from `FORMAT.md`) and the **container(s)** that read it. A rendered set can be compared to another and to a folder on disk, and reports differences file by file and, for text, line by line.
2. Write one renderer for each generated item, following `reference/FORMAT.md` **to the letter**. At least:
   - Postfix: relay domains, transport map, virtual mailbox map, recipient BCC map (including the catch-all entries), relay recipients map (only meaningful in "listed only" mode, and the empty form otherwise, exactly as specified), sender-login map;
   - Dovecot: the user file with **two lines per mailbox** and the catch-all mailbox's two lines;
   - signer: the configuration files chosen in E2-02, in the order and format of `reference/generated/dkim/`;
   - the **parameters that come from settings** (queue lifetime, recipient policy, `main`'s address, rate limit): produced in whatever form `FORMAT.md` fixed (a generated include file, or values applied by command). **If `FORMAT.md` does not say how a setting reaches its service, stop and record the question before writing anything.** The epic owner and the author of Epic 1's findings must settle it in writing;
   - the DNS texts per domain (`reference/dns-output/`), including the single-string and the split forms, built from the **public key** of the domain, which is an input to this renderer (read from the key store by a later layer, not by the renderer).
3. **Disabled domains**, **domains without mailboxes**, **catch-all on and off**, and the **empty state** must behave exactly as `FORMAT.md` specifies. (The empty-state rules were tested with the real containers in E1-10 and E2-11.)
4. Make the renderers **deterministic**: the same state in any internal order gives the same bytes. Test by building the same state in different insertion orders and comparing.
5. Write the **snapshot tests**:
   - **Reference tests:** render `reference/state/*.example.toml` and compare **against the reference folders themselves**, read directly from the repository (not copied into the test folder), so that if either side changes, the test fails. This is the single most important test of the ticket.
   - **Additional states:** for each fixture state (empty, one domain without mailboxes, a disabled domain, catch-all on, catch-all off, two domains, a domain with 100 mailboxes, a very large state), keep an approved snapshot of the rendered files, and fail when the output changes unexpectedly. Changing a snapshot is a deliberate action recorded in the commit message.
   - **Round-trip with the real containers** (integration test): render the reference state, put the files into the running prototype stack in place of the hand-written ones, restart or reload as `FORMAT.md` says, and run the **whole existing scenario suite** (01 to 67). Everything must still pass, which proves the renderer's output is not only equal to the files, but still works.
6. Write **property tests** that hold for any valid state:
   - every line in every generated file follows the line pattern for that file (no stray characters);
   - the `^` appears only as the separator in internal addresses, and the internal domain `L` appears only where it should;
   - the number of mailbox lines equals the number of mailboxes in the state (times two for Dovecot, plus the catch-all rule);
   - no password and no key material appears in any file other than the hashes in the Dovecot file;
   - rendering twice gives identical bytes;
   - no file ends without the newline the specification requires, and no line has trailing spaces.
7. Create the **drift guard**: a CI check that fails the build if a file under `reference/generated/` or `reference/dns-output/` is changed without a matching change in the renderer's tests. (Since the reference tests read the folders directly, any change in them either passes because the renderer already matches, or fails and forces attention. Verify both directions by making a deliberate change.)
8. Document in `admin/src/render/README.md` how to add a new generated file: the specification entry first, the reference example, the renderer, the tests, and the entry in the apply plan (E4-06).

## Acceptance criteria

- **A1 PASS:** the output for the reference state is **byte-identical** to every file in `reference/generated/` and `reference/dns-output/`. The test compares bytes, not text normalized in any way.
- Every fixture state has an approved snapshot, and the property tests pass for at least 1000 generated states each.
- The rendered reference files, installed into the prototype stack, **pass the whole scenario suite** (01 to 67).
- The empty state renders as specified and the stack starts with it.
- A deliberate one-character change in a reference file, and separately in a renderer, each make the build fail (shown with a throwaway branch).
- The question of how settings reach their services is resolved and written down.

## How to test

```
cd admin
cargo test render::reference          # reference folders compared byte for byte
cargo test render::snapshots
cargo test render::properties
cargo insta review                     # only when a snapshot change is intended

# With the real stack
cargo run --bin render-to -- ../reference/state ../prototype/config.rendered
diff -r ../prototype/config.rendered ../reference/generated        # no differences
cp -r ../prototype/config.rendered/* ../prototype/config/ && docker compose restart mta imap dkim
prototype/tests/run-all.sh                                         # 01 to 67
```

## Notes and pitfalls

- **Do not use a text-templating engine** for generated configuration. Build the text with plain, readable code. The reference is the template, and a templating engine hides small differences such as trailing newlines.
- Line endings and the final newline are the classic silent differences. The tests compare bytes for this reason.
- Sorting must use a **fixed, locale-independent** order (byte order of the lowercase names). Locale-dependent sorting changes the output between machines.
- When a rule in `FORMAT.md` is ambiguous, do not guess. Test what the reference does, and ask for the document to be made explicit.
- Never render a private key or a password. The renderer's inputs do not include them, so it cannot.

## Outputs

`admin/src/render/`, snapshot files, the render helper binary, the drift guard, the resolved decision on settings, results for A1.
