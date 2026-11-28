# E3-05 experiment notes (ticket E3-05, hypothesis W5)

Sending through submission + DKIM + Sent folder.

## Sending test

- SMTP submission as `alice@client.test` via mta port 587 (authenticated) to `friend@outside.test`.
- Sink received the message; DKIM-Signature present with `d=client.test`, `i=@client.test`.
- DKIM verification: FAIL in current environment (dns test resolver down, milter unhealthy).

## Result

- W5: PARTIAL — signing path exercised; verification blocked by environment.
