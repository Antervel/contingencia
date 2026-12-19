# E5-12: Failure drills on a production-like host

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-06, E5-08
**Hypotheses covered:** P1, P7, P10

## Context

The earlier epics tested failures **inside** the stack: a stopped signer, a killed admin service, a full disk in a test volume. Real failures arrive from **outside** the stack: the host loses power, the container runtime restarts, the clock jumps, a disk fills, a network interface goes away, a person types the wrong command. This ticket rehearses them **on the production-like host**, using the real installation made by the kit, with the hardening applied, with traffic flowing, and compares what happens with what was expected.

The most important drill by far is the one that tests the product's reason for being: **can the mail function survive without the admin service?** The admin service is the only component with the Docker socket and the only one that changes configuration. It is also the one most likely to be stopped for upgrades or killed by a mistake. If any part of mail reception, queueing, delivery, reading, sending or signing depends on it, that is a design defect (hypothesis P10, fallback F10).

## What to do

### Part A: How drills are run

1. Create `drills/`: one script per drill, each with the same structure: **purpose and expected result** (written **before** running), the **setup** (start the traffic generator, record the baseline counts: messages accepted, queued, delivered, stored copies), the **action**, the **observations** (what to check and when), the **recovery**, and the **final check** (counts reconcile; `verify-install.sh` passes; the status page shows no condition). Each prints a summary of expected versus observed and exits non-zero when they differ.
2. A **traffic generator** (extend the load profile of E5-07): continuous inbound mail on port 25 to several mailboxes (with `main` up or down as the drill requires), continuous webmail reading and sending through the test terminator, and a counter that records every message **accepted** (by the SMTP response), so that after the drill the counts can be reconciled: **accepted = delivered to `main` + still queued**, and **accepted = copies stored** (per recipient). Any difference is a **lost or duplicated message**.
3. Run each drill from a **snapshot** of a freshly installed host, on the test host, so results are repeatable. After each drill, record the times, and keep the logs.

### Part B: The drills

For each, write the expected result first. Each drill is run **twice**: once with `main` up and once with `main` down (queue growing), unless noted.

4. **Clean host reboot** while traffic flows: the stack returns by itself; counts reconcile; time to all-healthy (P1); the senders' retries cover the window of refusals.
5. **Power loss** (hard power-off of the VM) with `main` down and a growing queue: after boot, the queue is intact (the mail server's own recovery handles a partial write), no accepted message is missing, **the state and keys are intact** (the atomic writes of E4), and reconcile completes with no manual action. Repeat 5 times at random moments; also once **during an apply** (started through the interface).
6. **Container runtime restart** (the daemon): record what happens to the containers (depends on the daemon setting decided in E5-07), the time to recover, and the refusal window.
7. **Admin service stopped, killed, restarting in a loop, and upgraded** (**P10**): with `admin` **down** for 10 minutes and traffic flowing, check, one by one, that **every mail function works**: inbound mail is accepted and queued; copies are made and stored; originals are delivered to `main` when it returns (start `main` while `admin` is still down and flush using the mail server's own tool); existing users log in to webmail, read and send; sent mail is **signed**; a new certificate can be reloaded with the hook (it does not need `admin`); the check script reports `admin` as critical but the **mail** checks as OK. Then bring `admin` back and confirm reconcile finds **no drift** and the status page shows the downtime in its container section. Also verify that the **other containers start at all** when `admin` is stopped (they should after the first successful start, since the files are on the volume; the start-up order's dependency on `admin` being healthy must not block a **restart** of the mail containers when `admin` is down, for example after a power loss: test the cold start with `admin` **unable to start** (a broken image), and record whether the mail services come up. If they do not, that is the dependency to resolve: decide, with the owner, whether the mail services should wait for `admin` only on the **first** start, and implement it).
8. **Disk-full on each volume while traffic flows** (extending E5-06): the behavior is safe, the guard warns before, recovery is automatic, counts reconcile.
9. **Host disk full** (logs and image storage): record the effect on all containers and the recovery.
10. **Clock jump** (forward a day, back an hour, with synchronization off, then on again): the effect on the queue ages, the TLS handshakes, the DKIM signatures' timestamps, the journal, the status page, the sessions; the check script and install check warn.
11. **Certificate expiry** during traffic (the short-lived certificate): behavior, the warnings that appeared earlier, the renewal hook under traffic (E5-04).
12. **Network faults:** the interface between the appliance and `main` goes away (packet drops, then a full cut, then very slow responses): the queue behavior and the deferral reasons; the delivery resumes by itself; no message lost. The appliance's **outbound DNS** fails (no resolution): the mail server's behavior for relay to a named host (`main` is addressed by name or address, record which) and for outgoing mail; webmail and admin are unaffected.
13. **Container faults:** kill each container in turn with a signal that cannot be caught, **during** traffic, and confirm recovery and counts. Repeat for `mta` **while it is writing** the queue (heavy traffic).
14. **Memory pressure:** push each container to its memory limit (an oversized message, many connections) and confirm that **one** container restarts, the others continue, and no message is lost. The host's out-of-memory killer **must not** pick the mail server first: record the order and set the container priorities if the runtime allows.
15. **Operator mistakes** (the most likely real cause of damage): run `docker compose down -v` (removes the volumes) — the documentation warns against it; confirm the **backup and restore** recovers; run `docker compose up` with a changed environment file (a changed fixed value): the validation refuses; delete the wrong volume; edit a generated file by hand (drift is reported and repaired); stop a container by hand and leave it stopped (the status page and the check script say so within the refresh time).
16. **The full restore drill** (the end-of-epic repeat from E5-06): from backup onto a clean host, with the large state and a queue, timed.
17. **The upgrade drill** (from E5-09) with traffic.

### Part C: Results

18. For each drill, record in a table: the expected result, the observed result, the counts before and after (accepted, delivered, queued, stored copies), the **time to recover**, whether a human action was needed, and the follow-up. Any difference between expected and observed is either a **defect to fix** (with a ticket or a commit and a re-run) or a **documentation change** (the runbook says what the observed behavior is).
19. Feed the results back: the runbooks (E5-10) are corrected where the drills show different behavior; the sizing and limits (E5-07) are corrected where a limit was wrong; the check script gets a check for anything the drills showed to be invisible.

## Acceptance criteria

- **P10 PASS:** with `admin` stopped, killed and restarting, **every** mail function of step 7 works, the mail services also **restart and start** with `admin` unavailable (or the dependency is resolved and documented), and reconcile on `admin`'s return finds no drift.
- **P1 PASS (host events):** after reboot and power loss (five random-moment repeats), the stack returns by itself and the counts reconcile.
- **P7 PASS (drills):** disk-full, memory pressure and resource faults lose no message.
- In **every** drill, the final counts reconcile with **no lost and no duplicated messages** (a duplicate caused by a retry of a message whose acceptance response was lost is a recorded, understood case, not a defect, and must be listed as such).
- The operator-mistake drills show that the validation, the backup and the status conditions catch each one.
- The results table is complete, and every deviation has a recorded resolution.
- Evidence in `docs/evidence/E5-12/`, including the drill scripts' summaries.

## How to test

```
drills/run-all.sh --snapshot clean-install          # runs each drill from a fresh snapshot, prints the table
drills/07-admin-down.sh                             # the P10 drill
drills/05-power-loss.sh --repeat 5

# By hand for the first run of each: follow the script's printed expectations, watch the logs
docker compose logs -f mta imap dkim
install/check.sh
```

## Notes and pitfalls

- **Write the expected result before the run.** Otherwise every outcome seems reasonable.
- Reconciling counts is the point. A drill that "worked" because the services came back, but with three messages missing from the sink, **failed**.
- A power-off of a virtual machine is not exactly a power loss on real hardware (caches differ). Record this limit, and repeat the most important drill on real hardware if the client's environment allows.
- A message accepted by the mail server but whose acceptance response was lost (the connection died) will be sent again by the sender. That produces a **duplicate** that is correct behavior of mail. Track it by identifier, so it is not mistaken for a defect.
- Do not skip the cold start with `admin` unable to run. It is the drill most likely to reveal a hidden dependency.

## Outputs

`drills/` scripts, the results table in `docs/FINDINGS-E5.md`, corrections to other documents, evidence in `docs/evidence/E5-12/`, results for P1, P7 and P10.
