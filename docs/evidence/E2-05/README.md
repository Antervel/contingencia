# E2-05 experiment notes (ticket E2-05, hypotheses D4 / D5 first half)

## Effective Postfix milter settings (E2-05, ticket step 3)

- `postconf -n | grep -i milter` → **no global milter setting** (main.cf has none) ✓.
- `postconf -P | grep -i milter` → only the `submission` service entries:

```
submission/inet/milter_command_timeout = 10s
submission/inet/milter_connect_timeout = 10s
submission/inet/milter_content_timeout = 60s
submission/inet/milter_default_action = tempfail
submission/inet/milter_macro_daemon_name = ORIGINATING
submission/inet/milter_protocol = 6
submission/inet/non_smtpd_milters =
submission/inet/smtpd_milters = inet:dkim:8892
```

- Port 25 (`smtp/inet`) shows **no** milter; the only milter wiring is on the
  `submission` service ✓ (D4 first half confirmed).

Full outputs: `postconf-n.txt`, `postconf-P.txt` in this directory.

## First end-to-end signed messages (E2-05, ticket step 5 and 6)

- `alice-signed.eml`: submitted by alice@client.test on 587; DKIM-Signature
  `v=1; a=rsa-sha256; c=relaxed/simple; d=client.test; s=backup; i=@client.test`.
  Verified with the E2-04 harness: **dkimpy PASS, opendkim PASS** (both verifiers).
- `carol-signed.eml`: submitted by carol@other.test on 587; DKIM-Signature
  `v=1; a=rsa-sha256; c=relaxed/simple; d=other.test; s=backup; i=@other.test`.
  Verified with the E2-04 harness: **dkimpy PASS, opendkim PASS** (both verifiers).

Both signed messages carry no `Authentication-Results` header → signing-only
(the milter did not verify / did not add result headers) ✓.

## Wrong-key experiment (E2-05, ticket step 6)

- Temporarily pointed the `other.test` DNS TXT record at client.test's public key
  (`txt-record=backup._domainkey.other.test ...` swapped), restarted `dns`.
- `carol-signed.eml` then verified: **dkimpy FAIL, opendkim FAIL** → confirmation that
  the signature is made with other.test's own key ✓ (wrong key → fail).
- Record restored (other.test key put back); re-verification of `carol-signed.eml` →
  **PASS / PASS** again.

## Signup notes / findings (to be written in docs/FINDINGS-E2.md)

- The milter is attached **only** to the Postfix `submission` service via
  `-o smtpd_milters=inet:dkim:8892`; global (main.cf) milter setting absent; locally
  generated mail (`non_smtpd_milters`) left empty; failure action `milter_default_action=tempfail`;
  milter timeouts: connect 10s, command 10s, content 60s (Postfix defaults were 30s/30s/300s).
- milter_macro_daemon_name=ORIGINATING kept on submission (from E1-08).
- Signing-only confirmed: no Authentication-Results header added; milter Mode `s`.
- Signer needed no authentication knowledge to sign: with Mode `s`, dkimpy-milter signs
  when the From domain is configured and the connection is not flagged external
  (MacroListVerify); no extra macro was required.

## Epic 1 regression

- `prototype/tests/run-all.sh` → **ALL SCENARIOS PASSED** (E1-01 … E1-20).
