# E4-11: First-run setup and the settings page

**Epic:** E4 (Admin service and interface)
**Layer:** Interface
**Size:** M
**Depends on:** E4-10, E4-07
**Hypotheses covered:** A7, A9

## Context

The first time the appliance starts, there is no administrator and no settings. The person installing it opens the page and has to bring the system from nothing to a working, empty backup server, with no file written by hand (PRD FR-1, FR-2, FR-3, IR-2). Afterwards, the same person (or their successor) changes settings through one page, and each change is applied, verified and rolled back like any other (this ticket is the first to use the apply pipeline from a web page).

Two properties of the first-run page deserve care. It is reachable by **anyone on the internal network** until an administrator exists, so it must not let an unwanted visitor take over the appliance. And the values chosen at this moment (the selector, the mailbox domain `L`) are **fixed afterwards** by design.

## What to do

### Part A: First run

1. **Guard against takeover.** Before an administrator exists, the setup page requires a **one-time setup code**. The code is generated at first start and **printed once to the container's log** (and not stored anywhere readable by the web). It is the proof that the visitor has access to the host. Alternatively, if the installer supplied an **initial administrator password through a secret file** (PRD IR-2: "or sets it at first run"), the service uses it, creates the administrator at start, and the setup page is not offered at all. Implement both, and test both. Record in the operator guide how the installer chooses. The setup code is **invalidated** after use, and after a few wrong attempts the page is locked until the service restarts.
2. **The setup form** collects, with sensible defaults and explanations beside each field:
   - the administrator's password (twice; rules from E4-03; the generate button is offered);
   - the appliance's **public host name**;
   - the address (and port) of **`main`**;
   - the **DKIM selector** (default from Epic 2, with the warning that it must not equal the selector `main` already uses, and how to find `main`'s selector, text from E2-10), with the statement that it is **fixed after the first domain is added**;
   - the **queue lifetime** (default 100 days);
   - the **recipient policy** ("accept any address in a client domain", default, or "listed addresses only", with the explanation of what each means, from the PRD and E1-06);
   - the **submission rate limit** (default 1 per second, with the explanation that it is shared by all users).
   The name of **`L`**, set at install time through the environment (E4-01), is **displayed read-only** with the explanation.
3. On submission: validate all values (E4-02), create the administrator and the settings, write the state files (the first **commit**), and run the **first apply** (the initial render and reload of an empty configuration, using the empty-state rules from Epics 1 and 2). The page shows the apply's progress (the progress box) and ends on the login page with a clear success message, or shows the failure.
4. If the first apply fails, the administrator **exists** already but the system is not configured. Show the failure and offer **"retry"**, which is the same as the re-apply action (E4-14). Test this by making the first apply fail.
5. Check the **startup interplay with Epic 5's startup order**: other containers wait for `admin` to be healthy, and `admin` writes the empty configuration at its first start (even before the setup page is used), so that the mail services can start with valid, empty tables. Document what the other containers do **between** the first start and the end of setup (they run with the empty configuration, accept no mail for any domain, and are healthy). Test the stack from nothing.

### Part B: The settings page

6. A page that shows the current settings, grouped, with edit fields for the ones that can change:
   - public host name, address of `main`, queue lifetime, recipient policy, rate limit: **editable**;
   - the selector: editable **only until the first domain exists**, then read-only with the explanation (a selector change invalidates every published DNS record; the recommendation from E2-09 is that it is fixed);
   - `L`: **read-only always**, with the explanation that it is part of every mailbox's internal name and changing it needs a manual migration, described in the operator guide.
7. Saving builds the change set (E4-06), shows the **plan summary** ("the mail server will be reloaded"), runs the apply, and shows the result. A change that causes **no change in the system** (the values were the same) does nothing and says so.
8. Each setting's **effect** is explained next to it in plain language, with the consequence of a wrong value (for example, a wrong address for `main` means queued mail cannot be delivered: the apply's verification cannot detect this, so the page says it plainly and offers a **test connection** to `main`: a read-only attempt to open a connection to the address and port from the mail server's container, reporting whether it answers. Decide whether to build this (it uses a new known command in `mta`) and record the decision).
9. **Changing the administrator's password**: a separate form requiring the **current** password, with the new one twice. On success all **other** sessions are invalidated and the new hash is stored (an apply is not needed, since only `settings.toml` changes, but the state commit uses the same safe write).
10. **Concurrent edits**: the settings form carries the state's version identifier (E4-02). If the state changed between opening and saving, the save is refused with "settings changed since you opened this page; please reload".
11. **Busy handling**: if an apply is already running, the page says so and does not queue the save silently.

## Acceptance criteria

- **A9 PASS (setup part):** with no administrator, a visitor without the setup code cannot create one; with the code, one can, once; the code stops working afterwards; the setup page disappears. With the initial password secret, the administrator exists at start and no setup page is offered.
- From an empty volume, `docker compose up` followed by the setup page yields a **running, verified, empty** configuration, the login works, and the mail services are healthy. Evidence in `docs/evidence/E4-11/`.
- Every setting can be changed through the page, the plan summary is shown, the apply runs, and the effect is **visible in the live system** (the queue lifetime shown by the mail server's own tool, the recipient policy visible in the table, the rate limit in the submission configuration).
- A failing apply (injected) from the settings page rolls back, and the page shows the original values and the error.
- The read-only fields cannot be changed even by a crafted request (test by posting the field).
- Changing the admin password invalidates other sessions.
- Concurrent edit and busy cases give the documented messages.
- **A7 (part) PASS:** two browsers saving at the same time are serialized and each gets an accurate result.

## How to test

```
docker compose down -v && docker compose up -d --build           # truly empty start
docker compose logs admin | grep -i "setup code"                  # the one-time code
# Browser: open the page, wrong code, right code, complete the form
docker compose exec mta postconf maximal_queue_lifetime           # reflects the form value

# Crafted request for a read-only field
curl -s -b jar -d '_token=...&internal_domain=other.invalid' http://127.0.0.1:8080/settings -i   # refused

# Initial password via secret
docker compose down -v && ADMIN_INITIAL_PASSWORD_FILE=... docker compose up -d
```

## Notes and pitfalls

- The setup code is printed in the log, which is also what the status page shows (E4-14). The status page's log view must **never** show the setup code (filter it, or never print it to the same stream; decide and test).
- Do not store the setup code on disk in a form the web can reach. Keep it in memory, and print it again only when the service restarts and there is still no administrator.
- The "test connection to `main`" can be used to probe the network from the appliance. It accepts **only** the configured address, never a value from the request.
- Do not show the password hash of the administrator anywhere, including the settings page and the backup download (if the owner decides to offer one, E4-14).
- A settings page that **silently** accepts a value that makes the system unusable (a queue lifetime of 0, a rate limit of 0) must not exist. The ranges come from E4-02.

## Outputs

First-run flow, settings page, the change-password page, evidence in `docs/evidence/E4-11/`, decisions on the connection test and the secret file in `docs/FINDINGS-E4.md`.
