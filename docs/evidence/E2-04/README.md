# E2-04 experiment notes (ticket E2-04, hypothesis D10 / tooling D5)

Independent DKIM verification harness: test-only DNS service (`dns`) + two
independent verifiers (`verify`).

## Services (compose profiles)

- `dns` (profile `test`): dnsmasq answering TXT `_domainkey` records for the
  fixture signing domains. Image/package: `dnsmasq` `2.91-1+deb13u2` from
  Debian 13 "Trixie" (`debian:trixie-slim` + `dnsmasq` + `dnsutils`).
- `verify` (profile `test`): independent verifiers. Resolver: the `dns`
  container (`172.18.0.5`). Verifiers: dkimpy library (`python3-dkim 1.1.8-2`,
  shipped via `dkimpy-milter 1.2.3-3`) and OpenDKIM tools (`opendkim-tools
  2.11.0~beta2-9.1+b1`, with `opendkim-testmsg`).

## Calibration evidence (offline signing via dkimpy, no milter involved)

Messages were signed with the dkimpy library directly (no milter) using the
throwaway keys; raw bytes preserved (CRLF).

| Case | Message | Expected | dkimpy | opendkim | Result |
|---|---|---|---|---|---|
| good | `good.eml` (client.test key, selector `backup`) | PASS | PASS | PASS (rc=0) | ✅ PASS both |
| good | `good_mail.eml` (client.test key, selector `mail` → `main` key) | PASS | PASS | PASS (rc=0) | ✅ PASS both |
| tampered | `tampered.eml` (body char changed after signing) | FAIL | FAIL | FAIL (rc=70) | ✅ FAIL both |
| tampered_subject | `tampered_subject.eml` (Subject changed after signing) | FAIL | FAIL | FAIL (rc=70) | ✅ FAIL both |
| mismatch | `mismatch.eml` (signed client.test key, d=other.test) | FAIL | FAIL | FAIL (rc=70) | ✅ FAIL both (key mismatch) |
| nokey | `nokey.eml` (signed client.test key, d=outside.test) | FAIL "no key" | FAIL (rc=70, "dkim_eom(): Key retrieval failed") | FAIL (rc=70, no crash) | ✅ FAIL both, no crash |

All six calibration cases behaved exactly as expected → the harness is
trustworthy and can be used from E2-05 onward (first signed message through the
milter).

## Runbook (per ticket E2-04 "How to test")

```
docker compose --profile test up -d dns verify
docker compose --profile test exec verify dig +short TXT backup._domainkey.client.test
docker compose --profile test exec verify dig +short TXT backup._domainkey.nonexistent.test    # no answer

prototype/tests/lib/dkim.sh verify docs/evidence/E2-04/good.eml
prototype/tests/lib/dkim.sh verify docs/evidence/E2-04/tampered.eml
prototype/tests/lib/dkim.sh verify docs/evidence/E2-04/nokey.eml
```

(`dkim.sh` defines the shell helpers `dkim_verify`, `dkim_signature_info` and
`dkim_count_signatures`; call them as shell functions: `dkim_verify FILE`,
`dkim_signature_info FILE`, `dkim_count_signatures FILE`.)

## Notes and pitfalls

- Verification depends on the **raw bytes** of the message; CRLF endings were
  preserved (`-C` for opendkim, binary write in dkimpy). Evidence files are raw.
- DNS caching inside the `verify` container can hide a changed record; restart
  the service after changing records.
- A verifier that says PASS for a tampered message is broken; the two verifiers
  used here agree on all six cases.
- The `mta` container gained `dnsutils` (for `dig`) and the `dns` resolver
  (`172.18.0.5`) in this ticket; queries from `mta` answered correctly.
