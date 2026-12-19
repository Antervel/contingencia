# E5-02: Production Compose definition: order, health, restart, limits

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-01
**Hypotheses covered:** P1, P2

## Context

The Compose files used so far are **development** files: they publish test ports, mount prototype folders, and start things in whatever order is convenient. The production definition (`compose.release.yaml`) has different responsibilities:

- the whole stack must **start by itself, in a defined order**, from empty volumes and after a reboot, with no human help;
- each container's **health check must tell the truth**: if it says healthy, the service works, and if the service is broken, it says so;
- containers must **restart** after a crash, but not loop forever in a way that hides a problem;
- a **stop** must be orderly (the mail server and the admin service must finish what they are doing);
- a runaway container must not take the host down (memory, process and log limits);
- **only** the intended ports are published, and only to the intended addresses.

This ticket builds that definition and proves each property by breaking things on purpose.

## What to do

### Part A: Start-up order and health

1. **Define the order** from the dependencies found in the earlier epics:
   1. `admin` first (it renders the initial configuration; E4-01, E4-11);
   2. then `imap` and `dkim` (they read the configuration; they need no one else);
   3. then `mta` (it needs `imap` for delivery and authentication, and `dkim` for signing);
   4. then `webmail` (it needs `imap` and `mta`).
   Express it with health-based dependencies, so that a service starts only when what it needs is **healthy**, not merely started.
2. **Define each health check**, and **make it test a real operation**:
   - `admin`: the health route answers **and** the state files are loaded (not only the web server started);
   - `imap`: an IMAP greeting is received **and** a lookup of a known user succeeds, or at least the authentication service answers (record what is cheap and truthful);
   - `dkim`: the milter accepts a connection **and** reports its configuration loaded (the check chosen in E2-09);
   - `mta`: the mail server answers a protocol greeting on port 25 **and** its configuration check passes;
   - `webmail`: the login page returns a success status.
   For each, set the interval, timeout, number of retries and the **start period** (grace time during which failures do not count), and record the reasoning with the measured start times.
3. **Prove the checks tell the truth.** For each container, break the service in at least two **different** ways while the container keeps running, and show the check goes unhealthy: stop the service's process; make its configuration invalid (for `dkim`: remove its key; for `mta`: break a table; for `imap`: break the user file); fill its volume (where applicable); block its port. And show it returns to healthy when repaired. A check that stays healthy under any of these is changed (fallback F2).
4. **Prove the order.** On empty volumes: start the stack and record the sequence of health transitions with times. Then start with **each** container deliberately delayed or broken, and show the dependents wait (and do not start with missing configuration, and do not crash-loop uselessly). In particular: `mta` must never start accepting mail before the configuration for the **empty** state is in place.

### Part B: Restart and stop

5. **Restart policy.** Choose and record (recommendation: restart unless explicitly stopped). Test: kill each container's main process, and show it comes back healthy within a stated time. Test a **crash loop** (a container that fails at once, forever): record how Docker behaves (the restart delay grows), and confirm the status page and the check script show the repeated restarts as a condition (E4-14, E5-07).
6. **Stop behavior.** Set a stop grace period per container from measured shutdown times: the mail server (finish deliveries), the mailbox server (close sessions), the signer, the web server, and `admin` (the value decided in E4-09). Test `docker compose stop` and `down` and show that **no queued mail is lost** (the queue volume is intact and the next start delivers) and that the exit codes are clean.
7. **Whole-host behavior.** Test that after a clean host reboot and after a **power-off** (kill the VM), the stack comes back by itself in the right order, the reconcile of `admin` runs (E4-09), the queue and mailboxes are intact, and nothing needs a human. Record the **cold start time** to all-healthy (the target is in the epic's open decisions).

### Part C: Limits and exposure

8. **Resource limits** per container (memory, process count) from the sizing in E5-07 (set provisional values now, finalize there). Test that a container exceeding its memory limit is **restarted without taking others down**, and that the mail server at its limit **refuses or defers mail** instead of losing it (the queue is on disk). Record the limits and the evidence.
9. **Log limits.** Set the container logging driver limits (maximum size and number of files per container), so logs cannot fill the host's disk. Test with a log flood. Record how much history remains (this is the log retention decision of the epic).
10. **Networks and ports.** One private network; no container uses the host's network; **only** these ports are published: mail (25) to the configured address, webmail (80) to the configured address, and the admin interface (8080) to the configured **internal** address. Remove **every** prototype-only item (the list from E5-01 step 8) and prove it by `docker compose config` and by the audit in E5-03.
11. **Volumes.** Give the volumes **explicit, stable names**, with the purpose and the backup relevance commented (config, keys, mail, queue, webmail database). Confirm that a `down` without the remove-volumes option keeps them, and that the documentation warns against the remove-volumes option.
12. **Pinned images.** All image references are pinned (by version and digest in the release definition). A check fails if one is not.
13. Make `compose.release.yaml` **self-describing**: comments at the top stating what it is, which variables it requires, and that it is not to be edited by the installer (all changes go in the environment file).

## Acceptance criteria

- **P1 PASS:** from empty volumes, the stack reaches all-healthy in the defined order with no manual step, within the target time. After a clean reboot and after a power-off, it returns to service by itself, with the queue and mailboxes intact. Health transition logs are in `docs/evidence/E5-02/`.
- **P2 PASS:** for each container, every deliberate break in step 3 turns its health check unhealthy and the repair turns it healthy. The table of breaks and results is in `docs/FINDINGS-E5.md`.
- Dependents wait for the healthy state of what they need, shown with delayed and broken starts.
- A killed container restarts. A crash loop is visible as a condition.
- `stop` and `down` lose no queued mail.
- A memory-limit hit restarts one container and loses no mail.
- A log flood does not exceed the logging limit.
- The published ports are exactly the intended three, bound to the configured addresses, and nothing else is published.
- The whole scenario suite (01 to 97), adapted to run against the production definition where it applies (see the note), still passes.

## How to test

```
docker compose --env-file /tmp/test.env -f compose.release.yaml up -d
watch -n1 'docker compose ps --format "table {{.Name}}\t{{.Status}}"'         # the order of health transitions
docker compose events --since 5m --filter event=health_status                # record the sequence

# Break checks
docker compose exec dkim rm /keys/client.test/<key file>; sleep 40; docker compose ps dkim        # unhealthy
docker compose exec imap sh -c 'echo broken > /config/dovecot/users'; sleep 40; docker compose ps imap   # (restore afterwards)

# Restart / kill
docker compose kill -s KILL mta; sleep 30; docker compose ps mta

# Reboot and power-off on the test VM
sudo reboot ; # then measure time to all-healthy
# power-off from the hypervisor, then start

# Limits and logs
docker stats --no-stream
docker inspect --format '{{.HostConfig.LogConfig}}' $(docker compose ps -q)
```

Note: scenarios that need the test profile (the sink, the test DNS, the verification tools) run on the **test host** with an extra Compose file that adds the test services **on top of** the production definition, never by editing it. Create that extra file (`compose.test-overlay.yaml`) in this ticket.

## Notes and pitfalls

- A health check that only checks that a port is open is the most common false comfort. It stays green while the service inside is broken.
- "Healthy" must not be a precondition that **hides** a problem: a service stuck unhealthy forever blocks its dependents, which is correct, but the status page must show **why** (E4-14).
- A start period that is too long hides real start failures. Too short, and slow hosts produce false unhealthy states. Use measured times with a margin, and record them.
- Do not put a restart policy on a container that must **not** restart blindly after a failed data operation. Consider each one (none of the five does, but write down why).
- Do not remove the test overlay's separation. The production file must never need an edit to be safe.

## Outputs

`compose.release.yaml` (final), `compose.test-overlay.yaml`, the health check table, the start-up sequence evidence, cold start times, evidence in `docs/evidence/E5-02/`, results for P1 and P2.
