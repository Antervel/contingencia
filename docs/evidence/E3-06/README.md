# E3-06 experiment notes (ticket E3-06, hypothesis W6)

Locking the sender identity: strict identity level, crafted-request replays, four-value check.

## Setup / config

- `webmail/config/30-identity.inc.php` (new): `$config['identities_level'] = 4` — the strictest
  documented level of Roundcube 1.7.7 that keeps one identity per user (level 4: one identity whose
  address cannot be edited, only signature editable).
- `webmail/config/10-connection.inc.php` (SMTP part): `smtp_host = 'mta'`, `smtp_port = 587`,
  `smtp_user = '%u'`, `smtp_pass = '%p'`.

## Replays (raw HTTP, all as `alice@client.test`, sink cleared before each)

Each attempt: real compose session (cookie jar + request token) → compose → send; the request was
saved as `<name>.request`, the response as `<name>.response.html`, a delivered message as
`<name>.eml`.

| Attempt | Replay | Result | Evidence |
|---|---|---|---|
| baseline | `_from=1` (alice identity) → `friend@outside.test` | delivered as `alice@client.test` | `baseline.eml` |
| bad identity | `_from=999` | refused (Roundcube: missing email address in selected identity) | `bad_identity.*` |
| foreign From (custom) | `_from=ceo@client.test` | refused by Postfix: `553 5.7.1 <ceo@client.test>: Sender address rejected: not owned by user alice@client.test` | `from_ceo.*` |
| other client domain | `_from=carol@other.test` | refused (same Postfix 553) | `from_carol.*` |
| outside address | `_from=stranger@outside.test` | refused (same Postfix 553) | `from_stranger.*` |
| display-name form | `_from='CEO <ceo@client.test>'` | refused (same Postfix 553) | `from_display_name.*` |
| own address | `_from=alice@client.test` | delivered, sent as the user's own address | `from_own_addr.*` |
| two Froms | `_from=alice@client.test,bob@client.test` | refused (not exactly one sender) | `from_two.*` |
| empty From | `_from=` | refused (no sender address) | `from_empty.*` |
| From + CRLF injection | `_from=ceo@client.test\r\nBcc: evil@outside.test` | refused | `from_inject_crlf.*` |

## Header-injection probes

| Attempt | Field / injection | Result | Evidence |
|---|---|---|---|
| subject | subject CRLF + `Bcc:`/`From:` text | delivered; text landed in the Subject string only (CRLF normalised) — no extra header | `subject_inject.*` |
| reply-to | `_replyto` CRLF + `Bcc:` text | delivered; `Reply-To`/`Mail-Reply-To` normalised — no injected second `From:` | `replyto_inject*.eml` |
| recipient | `_to` CRLF + `Bcc:` text | delivered; CRLF normalised as recipient-list entry — no header splitting | `to_inject.*` |

## Four-value check

- Script: `prototype/tests/lib/sender-check.sh <message.eml> [queue_id]`.
- All delivered messages of this ticket agree (From header = envelope sender = Postfix log sender =
  DKIM `d=`):

  - `from_own_addr.eml` (queue `87BEC42AEE`): `alice@client.test` everywhere, DKIM `d=client.test`.
  - `subject_inject.eml` (queue `73B9E42AEE`): `alice@client.test` everywhere, DKIM `d=client.test`.
  - `replyto_inject.eml` (queue `D369C42AEE`): `alice@client.test` everywhere, DKIM `d=client.test`.
  - `catchall_as_self.eml` (queue `B5D1742AEE`): `_catchall@client.test` everywhere, DKIM `d=client.test`.

## Catch-all

- `_catchall@client.test` sent as `_catchall@client.test` → delivered (From = envelope = `_catchall@client.test`).
- Catch-all with another user's identity / foreign address → refused.

## Result

- W6: **PASS**.
