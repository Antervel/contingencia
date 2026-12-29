# Evidence: E5-07 (host requirements, sizing, the check script)

Laptop, Docker Desktop 28.3.3, 2026-12-29. Clean hosts: Docker-in-Docker
(`prototype/tests/e5-06/drill/`) holding the E5-06 large state (20 domains,
1000 mailboxes). Results in `docs/SIZING.md` and docs/FINDINGS-E5.md (E5-07).

| File | What |
|---|---|
| `cases.txt` | `install/check.sh` against every condition of step 8, produced for real on the release stack: **36 of 36** (`prototype/tests/e5-07/check-cases.sh`) |
| `cases-outage-final.txt` | the outage and queue-age cases again, after the probe of `main` was capped at 4 s (a stopped `main` made the check take 16 s): 5 of 5, 10 s |
| `cases-run1-31of34.txt` | the first run: 3 failures, all in the test or the message text (no `kill` program in the image; a doubled space), fixed |
| `clock.txt` | DKIM signatures made with the clock moved by an offset, checked by dkimpy and OpenDKIM; a certificate issued now, checked at an offset |
| `calib.txt` | disk per message: 200 plain and 20 with an attachment, `main` up and down |
| `load-main-up.txt`, `load-main-down.txt` | the load profile, 15 minutes each: messages, volume growth, CPU and memory per container; the queue's drain after `main` came back |
| `load-main-*-stats.txt` | the raw `docker stats` samples (every 15 s) |
| `cold-2.txt`, `cold-4.txt` | cold start, 3 runs each, on a clean host limited to 2 processors and 2 GB, and to 4 and 4 GB |
| `daemon-off.txt`, `daemon-on.txt` | the container runtime's daemon stopped and started again under the appliance, live restore off and on |
| `versions.txt` | Engine 26.0.2 with Compose 2.24.0: clean host, restore, checks, then `check.sh`. (Engine 28.3.3 with Compose 2.39.2: docs/evidence/E5-06/restore-final.txt, checks.txt.) |
| `suite-release.txt` | the scenario suite on the final release stack (open-file limits, Dovecot log to stderr): all 38 scenarios, 108 checks |
| `audit.txt`, `audit-breaks.txt` | the hardening audit on the production definition alone (93 checks, 0 failed), and each deliberate break detected |

Test addresses are fake (`*.test`).
