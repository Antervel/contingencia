# E4-14: Status page and operations (queue, logs, flush, re-apply)

**Epic:** E4 (Admin service and interface)
**Layer:** Interface
**Size:** M
**Depends on:** E4-10, E4-05, E4-09
**Hypotheses covered:** A10

## Context

During an outage, the administrator's first question is "is the backup working, and what is waiting for `main`?". After the outage: "is everything delivered, and can I switch the backup off?". The status page (PRD FR-19) answers these, and also tells the truth when something is wrong with the appliance itself: a component down, a signer that has lost its key, a configuration that has drifted from the state, an apply that left the system inconsistent.

The page must be **accurate before it is pretty**. A green indicator that is wrong is worse than no indicator.

## What to do

### Part A: What the page shows

1. **Components.** For each of `mta`, `imap`, `dkim`, `webmail` and `admin`: running or not, healthy or not, time since start, number of restarts, and the **version** (image commit and build time from the image labels, E1-13). A component that is restarting repeatedly is shown as such.
2. **Queue.** The number of messages waiting for delivery to `main`, and the **age of the oldest**, from the mail server's machine-readable queue listing (run in `mta`, parsed carefully: an unexpected line is counted as a parse warning, not ignored). A short text explains what the numbers mean: "messages waiting for the main server; they will be delivered when it returns". No message content and no addresses are shown (the administrator may read the queue with the tools, documented in the operator guide). **If the owner decides a list is wanted, it is a later addition.**
3. **Recent logs.** The last N lines (bounded, default 100) of each component, newest at the bottom, with a way to choose the component. The text is **escaped** (log lines can contain anything, including markup), size-limited, and **filtered so that the one-time setup code never appears** (E4-11). Secrets are not in the logs by design, and the leak tests (E4-15) check it.
4. **The last applies.** The last N results from the journal (E4-09): time, what changed (the plan summary), the result (applied and verified, rolled back, failed), the coverage statement, and any warning (a pending deletion). A failed apply shows its readable cause.
5. **Conditions that need attention**, shown at the **top** of the page and as a small banner on **every** page (so the administrator cannot miss them), each with a plain explanation and what to do:
   - the system is **inconsistent** (a rollback failed): "run repair";
   - the state file is **invalid** after a hand edit: the problems listed;
   - **drift** between the state and the live files or services;
   - a **missing key** for a domain, or an orphaned key;
   - **orphaned mail data** (listed, never deleted automatically);
   - **pending deletions** not yet completed;
   - the Docker socket is **not reachable**, or a required component is not running;
   - an **apply is running** now (with progress).
   When there is nothing to report, the page says **"No problems found"** and the time of the last check, not just a green color.
6. **Appliance facts** for the installer and the administrator: the public host name, the address of `main`, the queue lifetime, the recipient policy, the number of domains and mailboxes, and the version of `admin`.

### Part B: Actions

7. **Flush the queue**: asks the mail server to try delivering everything now (useful when `main` returns). A confirmation explains the effect and that it does **not** delete anything. The result shows how many messages remained afterwards after a short wait.
8. **Re-apply from state** (the repair action): runs the reconcile procedure (E4-09) on demand. A confirmation lists what it will do ("re-create the configuration files from the saved state, reload services and verify; keys and mail are never touched"). Shows the progress and result. It is the single recovery action, and it is the **only** way out of the "inconsistent" and "drift" conditions. Offered always, but **highlighted** when a condition calls for it.
9. **Check now**: runs the drift check and the structure verification immediately (read-only) and updates the page.
10. **No restart buttons.** There is deliberately no action to restart individual components in v1 (every restart goes through a plan or the repair). Record this decision and the reason (fewer ways to break the system) in `FINDINGS-E4.md`. The operator guide describes the command-line way for the installer.
11. Every action is **token protected**, **serialized** with applies (the busy message), and records its result in the journal.

### Part C: Behavior and performance

12. **Refresh.** The page updates its sections by polling at a modest interval (default 5 seconds, a setting), using the small script already in the interface, and works **without** the script (a manual reload shows the same information). Polling must **not** put load on the Docker socket in proportion to the number of open pages: cache each result for a few seconds, and share it between sessions.
13. **Docker unavailable**: the page still loads, shows the "cannot reach the container system" condition, and shows what is known from the journal and the state. It never shows an error page for this.
14. **Time and units**: times are shown in the server's time zone with the zone named, and ages in plain units (minutes, hours, days).
15. **Accuracy tests**: each indicator is tested against **real events** on the stack: stop `dkim` (shown within one refresh interval), pause `mta`, kill `imap` and let it restart, queue messages with `main` down and compare the count with the mail server's own listing, start `main` and flush, remove a key folder, edit a generated file by hand, leave a staging folder, and kill an apply midway. Each condition must appear and then **disappear** when the situation is resolved.

## Acceptance criteria

- **A10 PASS:** every indicator is accurate in the real-event tests, appears within one refresh interval and disappears when the cause is gone. Evidence (screenshots or saved page text for each state) is in `docs/evidence/E4-14/`.
- The queue number equals the mail server's own listing at the same moment for 0, 1, 10 and 200 queued messages, and the oldest age is correct within the refresh interval.
- The log view escapes markup (test with a log line containing markup), is size-limited, never shows the setup code, and shows no secrets (leak helper).
- **Flush queue** works: with `main` down and messages queued, starting `main` and flushing delivers them (the count goes to zero and the sink has them).
- **Re-apply** resolves drift, an inconsistent marker (after a rollback failure injected on the fake and on the real stack), and a leftover staging folder.
- The page works when the Docker socket is unreachable (simulate by making it unreadable for the service).
- Many open pages do not multiply calls to the Docker socket (count calls with the fake while 10 sessions poll).
- Banners appear on every page, and "No problems found" appears when appropriate.
- The "no restart buttons" decision is recorded.

## How to test

```
cd admin
cargo test status::           # parsing of the queue listing, the conditions logic, caching
cargo test web::status

# Real events (also in E4-15)
docker compose stop dkim ; sleep 6 ; curl -s -b jar http://127.0.0.1:8080/status | grep -i dkim ; docker compose start dkim
docker compose stop main
for i in $(seq 1 10); do swaks --server 127.0.0.1:2525 --from friend@outside.test --to alice@client.test --body "n$i"; done
docker compose exec mta postqueue -j | wc -l                                  # compare with the page
docker compose start main && # click flush, or the scripted equivalent
docker compose exec admin rm -r /data/keys/third.test                         # test only: the missing-key condition
docker compose exec admin sh -c 'echo x >> /data/config/generated/postfix/transport'    # drift (test only)
```

## Notes and pitfalls

- The queue listing format is the mail server's own and may change between versions. Parse it **defensively** and test with the real output of the pinned version, including an empty queue (which may print nothing at all).
- A log view is a content-injection surface: log lines come from the network (sender addresses, subjects). Escape everything.
- Do not turn the status page into a dashboard. It is a list of facts and conditions, with the actions that resolve them.
- If the page itself cannot determine a fact, it says **"unknown"**, never a default value that looks fine.

## Outputs

Status page and the three actions, the conditions logic, evidence in `docs/evidence/E4-14/`, results for A10.
