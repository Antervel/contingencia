# E3-07 experiment notes (ticket E3-07, hypothesis W7)

Error handling and what users see: browser-driven failure flows.

## Browser flow

- `prototype/tests/e2e/terminator-flow.mjs` (headless chromium through the test terminator,
  `docker compose --profile test run --rm browser node /scripts/terminator-flow.mjs`): login ->
  compose -> fill -> Send -> poll visible text -> dump.
- Driven by `SCENARIO` (send_ok), `RC_USER`, `RC_PASS`, `RC_TO`, `RC_SUBJECT`, `RC_BODY`.

## Control: healthy stack

- `e3_07_flow_imapup.log`: browser send (imap up) -> `sentOk: true`, final URL back to mail task,
  `Message sent successfully.`, ~1 s; delivered (sink +1, queue 0, Sent copy saved).

## F1: signer stopped (`docker compose stop dkim`)

- Browser send -> `sentOk: false`, user sees `SMTP Error (454): Authentication failed.`,
  ~1 s; nothing delivered (queue 0); no Sent copy; compose screen retained.
- Postfix side: `milter-reject: CONNECT ... 451 4.7.1 Service unavailable - try again later`.

## F4: `mta` stopped (`docker compose stop mta`)

- Browser send -> `sentOk: false`, user sees `SMTP Error (): Connection to server failed.`
  (Code: -1), ~1 s; nothing delivered (queue 0, sink clean); compose screen retained.

## F5: imap stopped while a session is logged in (dangerous case)

- Sequence: login (imap up) -> imap stopped during compose -> Send.
- Browser result: `sentOk: false`, user sees `Connection to storage server failed.` /
  `Server Error: Could not connect to imap:143: ... Could not save message in Sent in
  .../rcmail_sendmail.php on line 571`, final URL back to mail task; ~3 s.
- State: the SMTP send itself succeeded (message delivered, sink +1, queue 0); the Sent copy
  could not be saved (imap down). The user was not told the message was sent.

## Result

- W7: PARTIAL for the reproduced failures (F1, F4, F5 + control); remaining failures (rate limit,
  recipient rejected, too large, malformed recipient, no recipient/subject/body, session expiry,
  imap login, webmail restart, terminator unreachable) still to be recorded.
