# E3-04 experiment notes (ticket E3-04, hypothesis W4)

Receive path of messages for the webmail.

## Delivered messages

- Delivered via port 25 (postfix → BCC copy → LMTP → INBOX): plain, HTML, attachments, catch-all,
  long subject (batch delivered during E3-04 testing).

## Webmail task behaviour

- Task `mail` via the test terminator returned `"messages":[]` and `Mailbox is empty` while IMAP
  (separate client) saw the messages.

## Result

- W4: PARTIAL / BLOCKED at the webmail-listing level.
