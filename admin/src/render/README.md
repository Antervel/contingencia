# Renderers (Epic 4, ticket E4-04)

The renderers in this module turn a validated state (and, where needed, the
public key information of the domains) into the text of the generated files.
The reference files in `reference/generated/` and the texts in
`reference/dns-output/` are the contract: the renderers must produce
byte-identical output, including the header comments, the ordering, the
line endings and the final newline (ticket E4-04, step 1).

## Modules

- `RenderedFile` / `RenderedSet`: the output type. Each file records its
  relative path, its content (LF line endings, final newline; an empty
  content means a zero-byte file), the container that reads it, the mode
  (0600 for secret content such as the Dovecot passwd-file, 0640 for the
  other generated files) and the `secret` flag.
- Postfix renderers: `render_relay_domains`, `render_transport`,
  `render_virtual_mailboxes`, `render_recipient_bcc`,
  `render_relay_recipients`, `render_sender_login`.
- Dovecot renderer: `render_dovecot_users` (one login line and one
  delivery line per mailbox, grouped per mailbox; each entry is
  followed by a blank line except the last entry).
- Signer renderers: `render_dkimpy_milter_conf`, `render_dkim_keytable`,
  `render_dkim_signingtable` (from the list of `DkimKey`).
- DNS text renderer: `render_dns_txt` (from one `DkimKey`).
- `render_set` assembles the whole file set for a state: the Postfix
  tables, the Dovecot user file, the signer configuration files and
  the DNS texts.

## How to add a new generated file

Per the ticket (step 8):

1. The specification entry first: add the file to
   `reference/FORMAT.md` (header comments, line format, ordering) and to
   the reference folders.
2. The reference example: the file under `reference/generated/` (or
   `reference/dns-output/`) is the template; the renderer must produce
   the same bytes.
3. The renderer: a pure function of the state (and, where needed, the
   key information). It does no reading, no writing, no Docker calls, no
   clock and no randomness.
4. The tests: the reference test compares the rendered set against the
   reference folders byte for byte
   (`render_reference_state_matches_the_reference_folders`); the
   snapshot tests compare each fixture state against
   `admin/tests/snapshots/<state>/`; the property invariants check the
   line patterns, the `^` separator usage and the final newline.
5. The entry in the apply plan: the apply sequence table in
   `reference/FORMAT.md` (the apply plan is defined in E4-06).

The drift guard is the reference test: it fails the build if a file
under `reference/generated/` or `reference/dns-output/` is changed
without a matching change in the renderer's tests.

## Tests

- `cargo test render::` runs the render tests.
- `cargo test render_reference_state_matches_the_reference_folders`
  compares the reference state against the reference folders (this is
  the drift guard).
- `cargo test fixture_state_snapshots_match` compares the fixture
  snapshots.
- `cargo test property_invariants_hold_for_every_fixture_state`
  checks the invariants for the fixture states.
