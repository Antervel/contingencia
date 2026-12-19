# Epic 4 (admin) — inputs from Epics 1 to 3

This document collects, in one place, everything the Epic 4 author needs from the
earlier epics to build the admin service. It is written by Epic 3 (webmail), ticket
E3-13; it does not write Epic 4 itself.

## 1. Reference material

- `reference/FORMAT.md` — format specification for the generated configuration files
  (user/pass/maildir maps, relay/transport tables, copy and recipient-bcc maps, sender-login
  map) and the distilled apply sequence.
- `reference/README.md` — layout of the reference folder.
- `reference/state/`, `reference/static/`, `reference/generated/`, `reference/keys-layout/`,
  `reference/dns-output/` — state, static and generated artifacts referenced by the above.

## 2. Apply sequence tables (distilled from E1-09/E1-10)

- `mta` (Postfix): baseline hand-written config (E1-04) → apply sequence: state files for relay
  domains, transport, recipient maps, copy rule, recipient policy; each apply is verified and rolled
  back.
- `imap` (Dovecot): passwd-file user database / password database, Maildir homes, LMTP delivery,
  SASL socket for Postfix.
- `dkim` (dkimpy-milter): keys volume, key tables, signing tables, signing-only mode; restart on key
  change.

## 3. Verification commands

- Inside `mta`: `postconf -P`, `postqueue -p`, SMTP checks.
- Inside `imap`: `doveadm`/IMAP checks.
- Inside `dkim`: milter health (socket), signing behaviour.
- Webmail: `docker compose logs webmail`, scenario suite `prototype/tests/run-all.sh`.

## 4. Container names and commands

- `mta`, `imap`, `dkim`, `webmail`, `main`, `admin`, test-only `terminator`, `browser`, `dns`, `verify`.

## 5. Webmail facts the admin service must know (E3-13, ticket E3-13 step 1.11)

- The admin service writes **nothing** for webmail: the configuration is static in
  `webmail/config/` plus the mounted PHP ini, and the database is the `webmail-db` SQLite volume.
- Container states to show for webmail: running, healthy, restarting.
- Commands the admin may run for webmail: restart of the `webmail` container.
- Effect on users when `webmail` restarts: sessions live in the SQLite database (`session` table) and
  survive restarts; open drafts persist.
- Errors the status page should highlight for webmail: mta unreachable at send time, imap unreachable at
  send time (Sent copy), signer unreachable (temporary submission failure), rate limit hit.

## 6. Go/no-go context

- Epic 3 closed with **GO** for Epic 4 (`admin`): all hypotheses W1–W10 that could be closed passed or
  were handled; remaining PARTIAL items were pending webmail-side work owned by Epic 3 itself.
