# E5-11: Security review and threat model

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-03, E5-04, E5-05
**Hypotheses covered:** P11

## Context

Every earlier epic reviewed the security of **its own part**: the mail server's relay restrictions, the signer's keys, the webmail's identity lock, the admin service's inputs. A system is attacked **as a whole**, at the places where the parts meet and where one part's assumption is another part's gap. Examples already visible: webmail trusts the mail server's sender check, which checks the envelope and not the header; the admin service trusts its validation to keep user text out of commands, and the control layer trusts that validation again; backups contain the signing keys; the admin interface has no encryption on its network hop.

This ticket does the review **of the whole product** in a structured way, tests the claims with external-style scans, fixes what it finds, and writes down what remains, **with the assumption each residual risk rests on**. Its output is the document the client's security person reads, and the owner signs.

The environment is declared **internal and sealed**, which justifies several choices (plain HTTP for the admin interface, the Docker socket in `admin`, no spam filter). The review's most valuable function is to make those assumptions **explicit**, so that if the environment is ever less sealed than assumed, someone can see what changes.

## What to do

### Part A: The model

1. Write `docs/SECURITY.md` with these parts, built from the actual system and not from a template:
   1. **What is protected, and why it matters:** the mail in transit and at rest (the queue holds up to 100 days of messages; the stored copies), the signing keys, the user passwords (hashes), the administrator password, the ability to send mail as the client's domains, the availability of mail reception during an outage.
   2. **Who might attack, and from where:** an anonymous attacker on the internet (reaches only port 25); a malicious or compromised sender of mail; a user of webmail (an authenticated mailbox owner trying to exceed their rights); a person on the client's internal network with no credentials; a person on the internal network who has stolen the administrator password; a person with access to the host (an operator); an attacker holding a stolen backup; a compromised dependency or image (supply chain).
   3. **Trust boundaries** (as a simple diagram and a list): internet to `mta`; the web terminator to `webmail`; the internal network to `admin`; webmail users to `mta` and `imap` (through `webmail`); `admin` to the container runtime; container to container on the private network; the host to the volumes; the backups to wherever they go.
   4. **The threat table:** for each boundary and asset, the threats (using a standard structure such as spoofing, tampering, repudiation, information disclosure, denial of service, elevation of privilege), the **existing mitigation** with a reference to the ticket or document where it was built and tested, and the **residual risk** (low, medium, high) with its reason.
   5. **Assumptions** the security of the product rests on, each as a testable statement: the network around the admin interface is trusted; the terminator is the only client of port 80 and is trusted; the host is administered by trusted people and its disk is encrypted; the registry or the bundle source is trusted; the client's DNS is not tampered with; the base images are updated as needed.
   6. **Accepted risks**, each with who accepted it and when (filled in at sign-off).

### Part B: The review checklist (performed, with evidence)

2. **Attack surface inventory:** every port, route, command, file read or written by a network-facing process, and every input that reaches a command. Compare with the code and the configuration, and with the earlier tickets' lists (E4-05's command list, E5-05's exposure table). Differences are findings.
3. **Secrets inventory:** every secret (admin password hash, mailbox password hashes, signing keys, the certificate key, the initial password file, backups, the one-time setup code), where it is stored, who and what can read it (users, containers, processes), how it is protected, and what happens if it is exposed. Verify each claim by trying to read the secret from the places that should not be able to (from each other container, from webmail's container, from a non-root host user).
4. **Privilege inventory:** each container's privileges (from `docs/HARDENING.md`), the Docker socket's power, and the path from each less-privileged component to `admin` (is there any? what could a compromised webmail do to reach `admin` or the socket?). Test the claim: from inside a compromised `webmail` (use a shell in the container, as an attacker with code execution would), attempt to reach each internal port, read each volume, and use the network; record what is reachable. Do the same from `mta` and `dkim`. **Identify the most damaging realistic chain** (for example: code execution in webmail leads to authenticated submission to `mta` as any user whose password it saw? to reading all mail through IMAP? to `admin`'s port?) and record the mitigations or the residual risk.
5. **Data at rest and in logs:** what personal or sensitive data is in logs (addresses, subjects?), how long it stays (log limits), and what is on the volumes unencrypted (the host disk requirement). Search the logs of a full suite run for message content, passwords, tokens and keys (the leak helper from E4-03 extended to all containers).
6. **Supply chain:** pinned images and digests, the bill of materials, the scan results (E5-03), the dependencies of the admin service (audit), the pipeline's own permissions (E1-13, E4-01: the workflow's access, the actions pinned to commits), who can publish to the registry and what protects the account, how a malicious change would be noticed.
7. **Input handling in the whole:** the **injection suite** of E4-15 repeated through the **whole path**: hostile values in the bulk edit, domain names, mailbox names, subject lines and addresses in mail received on port 25 and submitted through webmail, headers in received mail, attachments names, log lines displayed on the status page, mailbox names reaching the deletion helper. For each, the effect (nothing) is confirmed.
8. **Mail-specific abuse:** the appliance as an **open relay** (tested from outside, E5-04), as a **backscatter source** (the recipient policy), as a **spam relay** through compromised webmail accounts (the rate limit: 1 per second combined; and what a compromised mailbox can send within it; what the signing means for the client's reputation: spam sent through webmail carries a valid signature for the client's domain), and as a **mail-bomb target** (resource limits).
9. **Denial of service of the safety net:** what an attacker without credentials can do to stop the appliance receiving mail: connection floods, oversized messages, many recipients, a huge queue, filling the disk with accepted mail (the queue lifetime is 100 days). Record the limits and the observed behavior; identify the cheapest attack and whether it is acceptable.
10. **Time of the outage:** the product is most needed when the client's systems are in trouble, and attackers know that outages are confusing. Consider **phishing during the outage**: the appliance's webmail address becomes known to users in an emergency. Record guidance for the client: a fixed, announced address, and no passwords by email.

### Part C: External-style verification

11. From the **outside host**, run automated scanners **against the production-like installation** (in the lab): a port and service scan (E5-05), a TLS configuration scan of port 25 (E5-04), a web application scan of **webmail** through the test terminator and of the **admin interface** (authenticated and not), a header check, and a basic mail-server test set (open relay, user enumeration, banner, protocol edge cases). Triage every finding: confirm, fix, or record as accepted with a reason and an owner. Keep the raw reports.
12. **A focused manual test** (by a person other than the author of each component): attempt to bypass the sender lock in webmail (E3-06), the admin session guard and CSRF protection (E4-10), the command list (E4-05), the preview-token mechanism of the bulk edit (E4-13), the key protection (E4-08), the firewall template (E5-05), and the restore script's safety checks (E5-06). Time-box each and record the attempts, including failures.

### Part D: Fix, retest, sign

13. Fix every **high** finding and every **medium** finding that is cheap. Each fix goes through its own branch, the full suite, and a retest of the specific finding. Record the findings in a table: description, severity, status, ticket or commit of the fix, retest evidence.
14. Update the other documents where a finding changes advice (the hardening document, the runbooks, the guides).
15. Present the **residual risks** to the owner, with the assumptions, in plain language, and record the owner's decision on each (accepted, to be reduced later, or blocking). **The review is complete only with the owner's recorded sign-off.**

## Acceptance criteria

- **P11 PASS:** no high-risk item remains unaddressed; every medium and low item is fixed or listed with an owner and a reason; the owner has signed the residual risks.
- `docs/SECURITY.md` has all six parts, derived from the actual system, with every mitigation traceable to a tested ticket.
- The secrets inventory was **verified by attempts** to read each secret from where it should not be readable.
- The compromised-container tests were done for `webmail`, `mta` and `dkim`, and the most damaging realistic chain is documented with its mitigation or acceptance.
- The scanner reports and the manual test records are stored, with every finding triaged.
- The leak search across all logs and volumes of a full run finds nothing.
- Every fix has a retest.
- The sign-off is recorded with the date and the person.

## How to test

```
# Compromised container simulation
docker compose exec webmail sh                       # as an attacker would, from inside
#   try: reach other containers' ports, read mounted volumes, call the docker socket path, read environment

# Scanners (from the outside host), against the lab installation
nmap -sV -p- <appliance> ; <tls scanner> <appliance>:25 --starttls smtp ; <web scanner> https://webmail.test ; <web scanner> http://<admin>:8080

# Leak search over a full suite run
for c in mta imap dkim webmail admin; do docker compose logs $c; done | grep -F -f /tmp/sentinels.txt     # nothing
sudo grep -r -F -f /tmp/sentinels.txt /var/lib/docker/volumes/*/_data 2>/dev/null | grep -v '<expected hashes>'
```

## Notes and pitfalls

- A threat table written **before** looking at the system describes the system the author imagines. Build it from the inventories and the tests.
- Scanners produce noise. Do not accept "no findings" or dismiss a finding without understanding it. Each is either fixed or explained.
- Keep the **assumptions** more visible than the mitigations. A mitigation is only as good as the assumption behind it.
- The review needs a reader who did **not** build the part under review. If nobody else is available, say so in the document and treat the review as weaker for that part.
- Never test against a system that is not the lab. All scans run against the lab installation.

## Outputs

`docs/SECURITY.md`, the inventories, the findings table with fixes and retests, scanner reports in `docs/evidence/E5-11/`, the owner's sign-off, results for P11.
