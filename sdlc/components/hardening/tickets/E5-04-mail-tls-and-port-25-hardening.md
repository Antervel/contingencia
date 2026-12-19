# E5-04: Mail TLS and port 25 hardening

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-02
**Hypotheses covered:** P4

## Context

Port 25 is the one service the **internet** reaches. Until now it has run with no encryption and with the defaults of the earlier prototypes. Two things are needed:

1. **TLS.** Other mail servers try to encrypt the connection (STARTTLS) when the receiving server offers it. A server that offers it with a valid certificate receives most of its mail encrypted, and the sender's logs show a healthy connection. The appliance must offer it, with a certificate for its **public host name**, and must also **deliver outgoing mail** to `main` and to the world over TLS when the other side supports it. (The webmail-to-`mta` hop on the private network stays unencrypted, by decision in E3.)
2. **Careful hardening.** The usual advice for mail servers is to reject anything suspicious. **A backup mail server must be the opposite of strict**: it exists to accept mail that the main server would have accepted, and refusing a legitimate message while `main` is down means the sender may give up. Every restriction must be weighed against the risk of losing real mail. And with no spam filter, the appliance will carry whatever arrives.

This ticket sets the TLS configuration and a **conservative, minimal** set of protections on port 25, and proves, with a variety of clients, that legitimate mail is still accepted.

## What to do

### Part A: Certificates and TLS settings

1. **Certificate handling.** The installer provides a certificate and a key for the appliance's public host name (the installer's responsibility; the client's own tooling obtains it). The certificate is mounted read-only into `mta` only (E5-01). Record the requirements: the certificate must cover the **host name used in the MX record**, include the intermediate certificates in the file (a full chain), and the key must be unencrypted and readable by the mail server's start-up process only. The validation step (E5-01) checks all of it.
2. **Server side settings** (mail received on 25): offer TLS to every client (opportunistic: do not require it, because many senders cannot), with the **most tolerant protocol settings that are still acceptable** (disable the protocol versions known to be broken, keep the older acceptable ones, record the exact versions and the reason), a sensible list of cipher suites (the default of the pinned version is usually right; record it and the review), session handling with a small cache, and logging of the TLS result for each connection (the protocol and cipher) so the findings can be measured.
3. **Client side settings** (mail the appliance sends: queued originals to `main`, and outgoing webmail mail): use TLS **when the other side offers it** (opportunistic), and **verify** the certificate only where the policy requires (`main`: decide with the owner whether to require TLS **with verification** for the relay to `main`; recommendation: require TLS with verification if `main` supports it, with the exact host name and its certificate authority configured, because a downgrade on that hop would be silent; otherwise opportunistic, with a recorded reason). Provide the setting for a trusted certificate authority file for the client side if `main` uses a private authority.
4. **Dealing with `main`'s certificate.** If `main` uses a certificate from a private authority or a self-signed one, the appliance needs the authority's certificate. Document how the installer provides it (a read-only mounted file), and what happens if it expires (the queued mail waits, with a clear deferral reason in the queue; the status page's queue count rises). Test it.
5. **Renewal without loss.** When the certificate is replaced, the mail server must start using the new one **without losing or refusing mail**. Write the hook the client's certificate tooling calls after renewal (`install/tls/reload-hook.sh`): it validates the new files, then reloads the mail server (a reload, not a restart), then checks the new certificate is served (a TLS handshake against port 25 and a comparison of the served certificate's fingerprint). Test with **short-lived certificates** under **continuous mail traffic** (a loop sending messages during the replacement): every message is accepted, none refused, none lost, and the served certificate changes. Test an invalid replacement (wrong key, expired, wrong name): the hook **refuses** and leaves the old one in place.
6. **Expiry behavior.** Let a short-lived certificate expire. Record what happens: inbound connections still work (opportunistic senders do not verify), and **how the administrator finds out**: the check script (E5-07) and the status page must warn **before** expiry (a threshold such as 21 days; the status page condition is a small addition to E4-14 and is recorded as a requested change, or implemented here if the owner agrees). The runbook (E5-10) covers it.

### Part B: Conservative protections on port 25

7. Review each of the following, decide for each **accept, reject, or leave default**, and record the reason with the **risk of losing legitimate mail** weighed explicitly. The recommended starting position is in brackets:
   - require a greeting from the client [yes, standard];
   - reject clients that give a greeting that is not a valid name [**no**: too many legitimate servers are misconfigured; record the measured rate];
   - reject senders whose domain does not exist in DNS [**yes**, but only for non-existent domains, not for temporary DNS failures, which must be deferred];
   - reject recipients that are not in a client domain (an open relay protection) [yes, essential];
   - the recipient policy (accept any address or only listed ones) [already decided in E1-06 and E4-11];
   - limits: maximum message size (E3-10), maximum recipients per message, maximum simultaneous connections per client and per server, the connection and message rates per client [set generous limits that stop only abuse, record the values and the measured normal traffic];
   - disable the commands that let outsiders probe for valid addresses [yes];
   - the greeting banner reveals only the host name [yes];
   - **no greylisting** [correct for a backup MX: it would delay mail further];
   - no content or reputation checks of any kind (excluded by the PRD).
8. **The protocol-smuggling and software-version checks.** Confirm the pinned Postfix version includes the fixes for the known SMTP smuggling issue (check the release notes of the pinned version, and test with the published test cases against the stack, recording the result), and record the version. If it does not, either update the base image or apply the documented mitigation.
9. **Open relay test** from the **outside host** (not from inside the stack): attempt to relay to an outside domain, to a client domain's internal addresses, to `L`'s internal domain (`.invalid`), and with forged sender domains. All must be refused (or accepted only where correct: mail **to** a client domain is accepted by design).
10. **Compatibility matrix.** Send mail to port 25 from a variety of clients and record the result: a modern client with TLS 1.3; one limited to TLS 1.0 and 1.1 (if the epic owner wants these kept, per the decision in step 2); one with no TLS at all; one that sends the greeting with an IP literal; one that sends the sender address with unusual but valid forms (a plus sign, a quoted local part, an empty sender for bounces); one that sends 8-bit content; one that uses a very large message; one that sends many recipients. Each legitimate case must be **accepted**.
11. **Abuse-handling tests** (expected to **reduce**, not eliminate, bad traffic): connection floods are limited without refusing normal use, an oversized message is refused early, and an excess of recipients is refused with a temporary error that a legitimate sender retries.
12. **Bounces and backscatter** (E1-06 finding): with "accept any address" mode, the appliance accepts mail for unknown addresses and `main` may later reject it. Record how those bounces are handled (they go to the envelope sender) and confirm the PRD risk text and the operator guide describe it. If the owner wants it limited, the "listed addresses only" mode is the control.

## Acceptance criteria

- **P4 PASS:** inbound mail is received over TLS from a modern client, outbound and relayed mail uses TLS where offered, certificate renewal under continuous traffic loses and refuses **no** message, and an invalid replacement is refused by the hook.
- The compatibility matrix is complete and every legitimate case is accepted. The accepted protocol range is recorded with its reason.
- The open relay test from the outside host refuses everything it should.
- Each protection in step 7 has a recorded decision with its reasoning, and no protection rejects a case from the compatibility matrix.
- The software version passes the smuggling check, or the mitigation is recorded.
- The warning before certificate expiry exists in the check script (E5-07) and the requested status page change is recorded or done.
- TLS results appear in the mail server's log for each connection.
- Evidence in `docs/evidence/E5-04/`.

## How to test

```
# From the outside host
openssl s_client -starttls smtp -connect <appliance>:25 -servername <host> </dev/null | head -30       # certificate chain, protocol, cipher
swaks --server <appliance>:25 --tls --from friend@outside.test --to alice@client.test              # TLS delivery
swaks --server <appliance>:25 --from friend@outside.test --to victim@elsewhere.test                  # must be refused
swaks --server <appliance>:25 --from x@y.test --to 'alice^client.test@copies.invalid'                # must be refused

# Renewal under traffic
( while true; do swaks --server <appliance>:25 --tls --from friend@outside.test --to alice@client.test --body "$(date)" --quit-after DATA >> /tmp/traffic.log 2>&1; sleep 0.5; done ) &
install/tls/reload-hook.sh /path/new-cert /path/new-key
openssl s_client -starttls smtp -connect <appliance>:25 </dev/null 2>/dev/null | openssl x509 -noout -fingerprint -sha256
kill %1; grep -c -i -E 'refused|error|4[0-9][0-9] |5[0-9][0-9] ' /tmp/traffic.log                    # 0

docker compose logs mta | grep -i 'TLS connection established' | tail
```

## Notes and pitfalls

- **When in doubt, accept.** Mail refused by a backup server may never be retried. Mail accepted and later unwanted is handled by `main` and the users.
- A **reload** keeps existing connections. A restart does not. Prove that the hook uses a reload and that a session open during the replacement completes.
- A test of TLS settings against only modern clients passes every time and means nothing. Include the old ones the epic owner may care about.
- Certificate files that are replaced **in place while being read** can cause a mid-read mismatch. The hook installs the new files atomically (rename) before reloading.
- Do not publish the certificate's private key to the other containers "for convenience". Only `mta` has it.

## Outputs

TLS settings and protections in the static configuration of `mta`, `install/tls/reload-hook.sh`, the compatibility matrix and decisions, evidence in `docs/evidence/E5-04/`, results for P4.
