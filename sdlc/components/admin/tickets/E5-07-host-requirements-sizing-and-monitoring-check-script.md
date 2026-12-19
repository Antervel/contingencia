# E5-07: Host requirements, sizing and the monitoring check script

**Epic:** E5 (Hardening and packaging)
**Size:** M
**Depends on:** E5-02, E5-06
**Hypotheses covered:** P1 (cold start time), P7 (guards)

## Context

Two questions every client asks before and after installation: **"what machine do we need?"** and **"how do we know it is healthy?"**

The first has been answered only in pieces: the queue can hold mail for 100 days, the scale test used 20 domains and 1000 mailboxes, each container has limits proposed in E5-02. They must be turned into numbers a person can buy: processors, memory, disk, and the host settings that mail systems depend on (above all **correct time**).

The second needs a **small, honest script** the client's monitoring can run, returning the standard states (OK, warning, critical, unknown), so that the appliance's condition is visible **before** the day `main` fails. A backup server that has been broken for six months is worse than none, because everyone believes it works.

## What to do

### Part A: Requirements and sizing

1. **Supported host.** Fix, with the owner (open decision), the operating systems and the minimum **Docker and Compose** versions. Test the installation on **each** supported combination (at least the oldest and the newest supported). Record what was tested.
2. **Host settings that matter** (each tested and written in `docs/SIZING.md` with the reason and the check):
   - **Time synchronization.** Correct time is required for DKIM signature times, TLS certificate validity, queue ages and log analysis. Test the effect of a clock that is **minutes off** and **days off**: record what breaks (signatures rejected by recipients, certificates considered not yet valid, queue age computations, and the status page). The install check (E5-08) verifies the host clock is synchronized, and the check script warns when it is not.
   - **Container runtime settings:** log rotation defaults at the daemon level (in addition to the per-container limits), the option that keeps containers running while the daemon restarts (decide and test), and the storage driver. Test a **daemon restart**: what happens to the stack.
   - **Kernel and limits:** the open-file limits for the mail services, the memory settings (swap, overcommit) that affect the mail server's behavior under pressure. Record only what the tests show matters.
   - **File system:** the type and the options of the file system holding the volumes (the mail store needs one that handles many small files; the queue needs reliable fsync). Record the recommendation and the risks of network file systems for the **queue** and the **mail** volumes (not supported, unless the tests show otherwise).
   - **Disk encryption at rest.** The queue holds up to 100 days of mail content, the mail volume holds copies, and the keys volume holds signing keys, all unencrypted on the volume. Record the **requirement** that the host disk is encrypted (the client's responsibility) and how to check.
3. **Sizing from measurements.** Use the scale installation (20 domains, 1000 mailboxes) and a mail load profile agreed with the owner (proposal: 1000 messages per hour of normal inbound traffic, with a peak of 10 times for five minutes, average message size 100 KB, 5% of messages with attachments of 2 MB). Measure, during a one-hour run with `main` up and then with `main` down:
   - CPU and memory of each container (average and peak);
   - disk growth per message in the `mail` and `queue` volumes (per message, with and without attachments), including the overhead of the copy (every incoming message is stored **twice**: once queued, once as the copy per recipient);
   - for the **100-day queue**: compute the disk needed from the per-message cost and the load profile, for a few scenarios (a one-day outage at normal load; a one-week outage; a worst case of a long outage at peak load), and write the **formulas** the installer uses with the client's own numbers;
   - apply times and verification times (from Epic 4);
   - network use.
4. Write `docs/SIZING.md`: the minimum and the recommended host (processors, memory, disk for each volume, and why), the formulas, the host settings, the supported combinations, and what changes if the client has more users or longer outages. Update the **resource limits** in the production Compose definition (E5-02) from these numbers, and re-run the suite.
5. **Cold start time** under this sizing (P1): measure from "start" to "all healthy" on the minimum and the recommended host.

### Part B: The check script

6. Write `install/check.sh`: a **read-only** script that prints one status line and exits with the standard monitoring codes (0 OK, 1 warning, 2 critical, 3 unknown). It checks, using only the container runtime and the appliance's own tools (no network access beyond the host):
   - every container is **running and healthy**, and has not restarted repeatedly in the last hour (warning at one restart, critical at a crash loop);
   - the mail port answers a protocol greeting **from the host**, and the webmail and admin health routes answer;
   - the **certificate** on port 25: days to expiry (warning at 21, critical at 7), and that it matches the host name;
   - the **queue**: the number of messages and the age of the oldest (warning and critical thresholds as options; defaults chosen with the owner, noting that a large queue is **expected** during an outage and is not by itself a fault; the script reports "queue age high while `main` is reachable" as the warning, by testing whether `main` accepts a connection from the mail server's container);
   - **`main` reachability** (informational): reported as part of the status text ("main reachable" or "main unreachable"), so the client's monitoring can tell the situation the product exists for;
   - **free space and inodes** of each volume and of the host's container storage (thresholds from E5-06);
   - the **host clock** synchronization state;
   - the **admin status conditions** that matter (inconsistent, invalid state, missing key, drift) by reading the admin service's status information through a safe, read-only route. If no such route exists for scripts, this ticket records the requirement and the smallest addition to `admin` (for example, a machine-readable status route restricted to local use, with the same session protections, or reading the journal and the marker files directly); implement it if small, or record it as a change request for the owner.
   - the **backup age** (the manifest date of the newest backup in a configured folder, if the client sets one): warning if older than the configured days.
7. Options: output format (a single line, or detailed lines), thresholds, and the destinations of the checks that depend on the client's setup. **A missing optional setting is skipped, not failed.**
8. **Test it** by producing each condition for real on the test host (stop each container, break a health check, let the certificate approach expiry, queue messages with `main` down for long enough to exceed a threshold, fill each volume to the thresholds, stop the time synchronization, leave a crash loop, remove a key folder) and checking the exit code and the message. Include **false-alarm tests**: during a normal outage (main down, small queue, all healthy) the script must report **OK or an informational status**, not a failure.
9. Document, in the installation guide and the runbooks, how to connect the script to common monitoring systems (the standard codes make it work with most), and a minimal alternative of running it from a scheduled job that sends a message to the administrator when it is not OK (using the **appliance's own** mail path is **wrong**, because it may be the thing that is broken; document the mistake).

## Acceptance criteria

- `docs/SIZING.md` exists with the supported combinations (each tested), the measured numbers, and the formulas. The formulas reproduce the measured disk use within a stated tolerance.
- The effect of a wrong clock is documented with evidence, and the install check and the monitoring script both detect it.
- The resource limits in the production definition come from the measurements, and the whole suite passes with them.
- The cold start time on the minimum and the recommended host is recorded and compared with the target.
- `install/check.sh` is read-only, returns the right code and message for **each** condition in step 8, and does **not** raise a false alarm during a normal outage.
- The check script's runtime is short (under 10 seconds on a healthy system).
- Evidence in `docs/evidence/E5-07/`.

## How to test

```
install/check.sh ; echo "exit: $?"                          # healthy: 0

docker compose stop dkim ; install/check.sh ; echo "exit: $?"          # critical, names dkim
docker compose start dkim

docker compose stop main ; (send messages) ; install/check.sh          # informational: main unreachable, queue growing, status OK
sudo timedatectl set-ntp false ; sudo date -s '+3 days' ; install/check.sh   # warning or critical: clock
# restore the clock afterwards

# Sizing run
prototype/tests/load-profile.sh --duration 3600 --rate 1000          # test tool built in this ticket
docker stats --no-stream >> /tmp/stats.log                           # sampled every minute
```

## Notes and pitfalls

- A monitoring script that raises alarms during the outage the product is **built for** will be turned off by the client. Test the false-alarm cases carefully.
- Run the load profile **with and without** `main` up. The queue grows only when it is down, and the disk cost is different.
- Measure disk per message **after** the mail server and mailbox server have settled (indexes, directories), not only right after delivery.
- Every limit is a trade-off. A memory limit that is too low makes the mail server restart under a peak. Prefer limits with a margin, and record the margin.
- The script must not need root where it can avoid it, and must never print a secret or a message address.

## Outputs

`docs/SIZING.md`, `install/check.sh` and its tests, the updated resource limits, evidence in `docs/evidence/E5-07/`, cold start times, requests for changes to the status page or `admin` (if any) recorded for the owner.
