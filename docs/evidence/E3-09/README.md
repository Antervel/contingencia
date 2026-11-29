# E3-09 experiment notes (ticket E3-09, hypothesis W9)

## Browser flow

- `prototype/tests/e2e/terminator-flow.mjs` (headless chromium through the test terminator).
- Scenarios: `send_ok` (login -> compose -> fill -> Send -> poll) and `restart`
  (login -> compose -> fill -> wait `IMAP_WAIT` seconds -> (external restart of a service)
  -> poll). Driven by env: `SCENARIO`, `RC_USER`, `RC_PASS`, `RC_TO`, `RC_SUBJECT`, `RC_BODY`,
  `IMAP_WAIT`.

## Run e3_09_flow_restart4.log — webmail restart with open compose

- Compose task/draft id: `13036580356b0b6267dfe86` (opened at 23:20, webmail container restarted
  at 23:23:33 while the flow was in its wait window).
- After the restart: still on `?_task=mail&_action=compose&_id=...`, same draft id, compose form
  rendered; no error. Session (database-stored) and draft state survived.

## Run e3_09_flow_imaprestart2.log — imap restart with open compose

- Compose draft id: `4305386526b0c2a927eff1`; imap container restarted at 13:37:31 mid-wait.
- After the restart: same draft id preserved, compose form rendered, no error; send afterwards
  produced no new delivery.

## Findings

- Roundcube 1.7.7 session storage: SQLite database (`session` table, `/var/roundcube/db/sqlite.db`
  on the `webmail-db` volume) — survives restarts.
- Webmail restart / imap restart during an open compose session: draft id and task state survived;
  no user-visible error after the restart.
- Sends performed right after a restart were not confirmed/delivered in these runs (inconclusive UI
  signal; no new sink entries).
