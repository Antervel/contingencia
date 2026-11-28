# E3-03 experiment notes (ticket E3-03, hypothesis W2)

Login with the full address and session isolation for the webmail.

## Setup / config

- `webmail/config/10-connection.inc.php`: IMAP `imap:143` (no `ssl://` prefix, plain text on the
  private network hop), SMTP `mta:587`, `username_domain` empty (no suffixing), `login_lc = 2`
  (lowercase full login before IMAP auth).
- `webmail/config/30-login.inc.php` (new): `session_lifetime = 1440` (24 h), `login_rate_limit = 3`,
  `display_product_info = 1`.
- IMAP fixture fix during this ticket: `bob@client.test` stored password hash did not match the
  canonical fixture `bob-pass` (`doveadm auth test` failed since E1-10); replaced hash, auth OK.

## Valid logins (step 2, through the test terminator)

- Web logins through `https://localhost:8443/` (terminator) for `alice@client.test`/`alice-pass`,
  `bob@client.test`/`bob-pass`, `carol@other.test`/`carol-pass`, `_catchall@client.test`/`catchall-pass`:
  all four returned `302 -> /?_task=mail` (INBOX task reached = success).
- Marker messages delivered per mailbox; IMAP-level counts via `imap_check.py` = 1 for each.

## Refused logins (step 3)

- Wrong password, unknown user, internal name (with password and empty), empty user/password, user
  without domain, wrong domain → all refused (HTTP 401 through the web login flow).

## Isolation (step 4)

- Per-session identity resolved to the logged-in user in each session (alice/bob/carol/_catchall).
- Session cookie replay resolves to the session's bound user.

## Result

- W2: **PASS** for the login part; fixture bug for bob found and fixed.
