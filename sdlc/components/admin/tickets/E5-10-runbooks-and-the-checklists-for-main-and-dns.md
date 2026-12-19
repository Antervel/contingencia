# E5-10: Runbooks and the checklists for `main` and for DNS

**Epic:** E5 (Hardening and packaging)
**Size:** M
**Depends on:** E5-04, E5-06
**Hypotheses covered:** none (deliverable ticket), supports P11

## Context

The product exists for a few specific days: the day `main` goes down, the days it stays down, and the day it comes back. On those days the people who use the appliance are under pressure and may not have touched it for a year. The documents they need are not reference manuals but **runbooks**: for each situation, what to check, what to do, in what order, and how to know it worked.

Two other documents are about **other people's systems** that the appliance depends on and the product cannot change: the client's main mail server, and the client's DNS. The PRD makes both a human task, so the product's responsibility is to tell that human **exactly** what to do, precisely enough to be done once and correctly. One of the most important facts about `main` has not been written anywhere: when the appliance **relays queued mail to `main`**, `main` sees the connection coming from the **appliance's address** and not from the original sender's server. Its own anti-spam checks (sender address checks, greylisting, rate limits, reputation) will judge the appliance. If they reject or defer the relayed mail, the whole safety net fails exactly when mail is delivered. The checklist must say how to configure `main` to **trust the appliance**.

## What to do

### Part A: Checklist for `main`

1. Write `docs/MAIN-SERVER-CHECKLIST.md`, a list for the person who runs the client's main server, in plain terms (not tied to one product, with notes for common products where they are known):
   - **Accept mail from the appliance's address** on port 25 for all of the client's domains, **without** requiring authentication (the appliance relays like any backup server).
   - **Treat the appliance as a trusted relay**: do not apply sender-address (SPF) checks to the connection from the appliance's address (the original senders' servers are not the ones connecting); do not greylist it; do not apply connection or message rate limits that would throttle a queue flush after a long outage (the queue may hold thousands of messages delivered in a burst); do not reject on the appliance's reverse DNS or reputation lists; accept the original `Received` headers.
   - **Keep the original DKIM signatures valid** (nothing in the relay changes them, E2-07). Note that `main` should still evaluate **DKIM** and the sender's DMARC policy normally, on the original signatures. Explain why SPF will fail for relayed mail and DKIM is what carries it.
   - **Message size limit** at least equal to the appliance's (E3-10), so the appliance never accepts a message that `main` will refuse after the outage.
   - **Recipient validation**: if `main` rejects unknown recipients, tell the administrator the effect: the appliance (in "accept any address" mode) accepts mail for those addresses, `main` rejects it later, and the **bounce goes to the sender** (backscatter). Explain the "listed addresses only" mode as the control.
   - **TLS**: whether `main` offers TLS and with what certificate; what the appliance needs to verify it (E5-04).
   - **Outbound mail from `main`** is unchanged. If the client wants outgoing mail from the **appliance's webmail** to be accepted by recipients, SPF (DNS checklist) lists the appliance.
   - **Mailbox naming**: mailboxes on the appliance must correspond to real addresses on `main`; the appliance does not check this.
   - **After the outage:** check `main`'s logs for the flush, confirm the count of delivered messages matches the appliance's queue count (E4-14), and look for rejections.
2. **Test the checklist's central claim** in the lab: configure the fake `main` as a mail server with typical protections (SPF check on the connecting address, greylisting, a connection rate limit) and show that the **relayed mail is rejected or delayed** without the checklist's settings and **accepted** with them. If a real mail server is available to the project for this test (the epic owner may provide one, otherwise note it for Epic 6), use it.

### Part B: Checklist for DNS

3. Write `docs/DNS-CHECKLIST.md`, consolidating the texts from E2-10 and E4-12 and the PRD, for the person who edits the client's DNS. For each client domain, in the order to do them:
   1. **The DKIM record** under the appliance's selector (what it looks like, where it comes from in the admin interface, the single-string and the split forms, how to check it).
   2. **SPF**: **add** the appliance's address to the existing record (never replace; one record per domain; the limit on lookups), with worked examples for common cases.
   3. **DMARC**: check the existing record and leave it; what to do if none exists (a monitoring-only starting record, and the warning that it is domain-wide).
   4. **The appliance's own host name** (an address record) and its **reverse DNS** (the pointer from the public address to the host name; why it matters; who sets it, usually the provider).
   5. **MX records**: the appliance as a **lower-priority (higher-number)** mail exchanger than `main`, for each domain. The **effect on traffic** is written plainly: senders try `main` first, and use the appliance only when `main` does not answer. Explain the timing (DNS caching: add the MX **well before** the day it is needed, not during the outage), and that some senders also use lower-priority servers while `main` is only slow.
   6. **Webmail's address** (the name users open, pointing at the client's terminator), if it is a new name.
   7. **Checks**: commands to verify each item from any machine, and how to read the results.
   8. **Removing** the records when a domain is removed from the appliance.
4. Test every example command against the **test DNS** (E2-04) and the examples of record text against the renderer's output (a test compares the document's examples with `reference/dns-output/`, so the document cannot drift).

### Part C: Runbooks

5. Write `docs/RUNBOOKS.md`. Each runbook has: **when to use it**, **before you start** (what you need), **steps** (numbered, one action each, with the expected result), **how to know it worked**, **if it did not**, and **who to tell**. At least:
   1. **Main is down** (the reason the product exists): confirm the outage from the appliance's side; check the MX records are in place; check the status page; tell the users the webmail address, the sign-in method, and what they will and will not see (E3-12 user guide); watch the queue and the disk (sizing); what **not** to do.
   2. **Main is back**: confirm `main` is up and accepts mail from the appliance; **flush the queue**; watch the count fall to zero; check `main` logs for rejections; tell the users to return to the normal system; what to do with mail users sent from the backup (it exists only on the appliance; the user guide says so); when it is safe to consider the outage over; check the appliance returns to normal condition. Decide with the owner whether to offer a **recommended review** of the stored copies afterwards.
   3. **Main was down for a long time** (queue approaching its lifetime or the disk): the thresholds, what happens to mail past the lifetime (it bounces to the sender), the options (increase the queue lifetime in settings, free the disk, move the volume), with the consequences.
   4. **A disk is filling** (each volume): what to look at, what is safe to delete (almost nothing in the data volumes: describe the exact safe actions), how to add space.
   5. **The certificate is expiring or expired**: the renewal and the hook (E5-04), what the effect of an expired certificate is, how to verify.
   6. **A container is not healthy or keeps restarting**: the table of containers, what each failure means, which logs to read, when to use **re-apply**, when to call support, what to send them.
   7. **The status page shows a condition**: each one, with the action (from E4-14 and E4-16).
   8. **Restore after losing the host** (E5-06): the exact procedure, the order, the checks, the expected duration.
   9. **A backup (or a key) may have been stolen or exposed**: replace the keys (the explicit operation of E4-12), publish the new DNS records, remove the old ones, rotate the administrator password, review the logs, and the effect on mail signing during the change.
   10. **The administrator password is lost**: the emergency procedure (from E4-16) without losing data.
   11. **Replace the host with a new one (planned)**: backup, install, restore, switch addresses, DNS changes, the order.
   12. **Add a domain** and **remove a domain**: the **whole** procedure across the appliance, DNS and `main` (the checklists), in one place, with a final test.
   13. **Upgrade** (a summary pointing to `UPGRADE.md`).
   14. **Decommission** the appliance: backups, destroying data (the stored mail and keys), DNS cleanup, the order.
   15. **Yearly review**: certificate, DNS records still correct, passwords, mailboxes and domains still wanted, backups restorable (a restore drill), upgrades, the check script's alarms still reaching a person.
6. **Exercise the runbooks.** Run at least these on the test host with a person who did not write them, using only the document, and fix the documents until the person succeeds without help: **Main is down**, **Main is back**, **A disk is filling**, **The certificate is expiring**, **Restore after losing the host**, **Add a domain**, and **The status page shows a condition** (three conditions). Record the time and the hesitations. The others are reviewed by a second reader and, where cheap, run.

## Acceptance criteria

- The three documents exist, every command in them was run, and every record example matches the output of the product (test-checked).
- The lab test of the central claim about `main`'s protections is recorded: relayed mail is refused or delayed **without** the checklist's settings, and accepted **with** them (or the claim is corrected from the evidence).
- Each runbook has all six parts, and the seven runbooks listed in step 6 were followed successfully by a person who did not write them.
- The runbook for `main` coming back leaves the appliance in a normal state, and the queue count at the appliance equals the count delivered at `main` in the exercise.
- The documents state their own check date and the version they were checked against.

## How to test

```
# Document examples as tests
cargo test --manifest-path admin/Cargo.toml docs::dns_examples_match_reference
# Commands: run each in a terminal and paste only what worked

# Runbook exercise: start the test host from the snapshot, hand the person the document, observe, time
```

## Notes and pitfalls

- A runbook that begins with background reading will not be read at 3 a.m. Put the **action** first and the explanation after.
- Do not write "contact the administrator". The reader **is** the administrator. Say what to look at and what to do.
- Do not promise what the appliance cannot do. It does not synchronize read state, sent mail or deletions with `main`. Say so at the point the reader would otherwise assume it.
- The checklist for `main` is only as good as the **most restrictive** mail server it describes. Write the principle (trust the appliance's address, do not judge the original senders by it), then the examples.

## Outputs

`docs/MAIN-SERVER-CHECKLIST.md`, `docs/DNS-CHECKLIST.md`, `docs/RUNBOOKS.md`, the lab evidence in `docs/evidence/E5-10/`, exercise records in `docs/FINDINGS-E5.md`.
