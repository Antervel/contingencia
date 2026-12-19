# Deliberate breaks (ticket E4-15, step 12)

Each break was applied to the source, the named tests were run, and the source was
restored (git checkout). Run on 2026-12-19.

| Break | Hypothesis | Tests that failed |
|---|---|---|
| A trailing space in the rendered transport map | A1 | `render::tests::transport_renders_main_from_settings`, `fixture_state_snapshots_match`, `render_reference_state_matches_the_reference_folders`, both property tests (5 failed) |
| The verification accepts any answer for a table key | A4 | `apply::verify::tests::verify_fails_when_a_table_value_is_wrong` |
| The guard no longer checks the session token | A9 | `web::tests::routes_guard_every_route_with_and_without_a_session` |

Not yet run: a mailbox step before the signer step (ordering property test), key creation
when the folder exists, a password in a log line, and a journal entry skipped before a step.
