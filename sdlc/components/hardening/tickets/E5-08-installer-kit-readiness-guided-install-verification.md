# E5-08: Installer kit: readiness check, guided install, verification

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-01, E5-02, E5-07
**Hypotheses covered:** P8

## Context

An installation by a person following a long document makes mistakes at the same places: a wrong host name in the certificate, a port already in use, the wrong group number for the Docker socket, a firewall that blocks mail, a clock that is off, a typo in an address. The product's reliability at the client depends on how few of these reach production.

The installer kit has three scripts with three different jobs, each simple and each testable:

1. **`preflight.sh`** looks at the host and the settings **before** installing, changes nothing, and tells the installer exactly what to fix.
2. **`install.sh`** does the installation steps in the right order, idempotently (running it twice does no harm), and stops on the first real problem.
3. **`verify-install.sh`** proves **after** installation that the appliance works, without changing anything the client cares about, and without the test-only services.

The documents (E5-13) describe the procedure. The scripts make the procedure hard to do wrongly.

## What to do

### Part A: `preflight.sh`

1. A **read-only** script, no changes to the host. Each check prints PASS, WARN or FAIL, with one line of explanation and, for WARN and FAIL, what to do. It exits non-zero if any FAIL. Checks (group them and order them from basic to specific):
   - **Host:** the operating system and its version against the supported list (E5-07); the architecture; the container runtime and Compose versions against the minimums; the user running the script can use the runtime; enough **free disk** per intended volume location and in the runtime's storage; enough **memory**; the clock is synchronized; the host's own firewall tool state (informational).
   - **Container runtime:** the socket path; **detect the socket's group number** and print it for the environment file (E5-01); the daemon's log settings; whether it restarts containers after a daemon restart (informational).
   - **Network:** the ports the installer chose (25, 80, 8080 or their configured replacements) are **not already in use**; the chosen bind addresses exist on the host and are not wildcards (WARN); the **outside** resolution of the appliance's host name (informational: DNS is a human task, but a warning if the name does not resolve to this host's address); reverse DNS of the public address matches the host name (WARN, with the reason: mail from the appliance will be distrusted otherwise); **`main` is reachable on port 25 from this host** (WARN if not; it is a human task to allow the appliance's address on `main`); outbound port 25 to the internet is not blocked by the provider (WARN with a clear message; many providers block it).
   - **Settings:** the environment file passes the validation of E5-01.
   - **Certificate:** present, matches the key, covers the host name, not expired, expires in more than 21 days, full chain present.
   - **Images:** either the registry is reachable and the pinned images exist, or the **offline bundle** is present and its checksums verify (E5-09).
   - **Existing installation:** detects one (volumes, containers, state files) and says so; if present, the fixed settings (L, project name) are compared and mismatches are FAIL.
2. **No false confidence:** a check that **cannot run** (a missing tool, a timeout) prints UNKNOWN and counts as a WARN, never as PASS.
3. Test each check by creating its failing condition on the test host (a port in use, a wrong certificate, a clock off, a missing tool, a blocked outbound port 25, a wrong group number in the file...) and confirming the message, with a table in `docs/evidence/E5-08/`.

### Part B: `install.sh`

4. The guided installation, **idempotent**, with a **dry-run** option and a **step-by-step** option that asks before each step. Steps, in order, each printing what it does:
   1. run `preflight.sh`, and **refuse to continue on any FAIL**;
   2. create the **volumes** with the explicit names and the right ownership;
   3. place the **secret files** with owner-only permissions (the initial administrator password: **generate one** and show it **once** at the end if the installer does not provide one, with the instruction to change it at first login; or use the one provided);
   4. **load or pull the images** (offline bundle or registry), verifying the pinned digests;
   5. start `admin` first, wait for **healthy**, then start the rest in the production order and wait for all-healthy, with a time limit and a clear failure message that names the unhealthy container and prints the last lines of its logs;
   6. print the **next steps**: the address of the admin interface, **where to read the one-time setup code** (or that the initial password is in use), the address of webmail, the DNS actions that remain, and the command to run `verify-install.sh`.
5. **Idempotence.** Running the script on an installed system does **nothing destructive**: it recognizes the installation, verifies it, and reports. A partially completed installation continues from where it stopped. **It never removes volumes**, never regenerates a secret that exists, never overwrites the environment file.
6. **Failure handling.** Every step has a clear failure message and leaves the host in a state from which running the script again is safe. Test a failure at each step (kill the script, make a step fail), and then re-run.
7. **No secrets in output.** The script prints no secret except the generated initial password at the end, once.

### Part C: `verify-install.sh`

8. A **non-destructive** check that an installation works. It uses **only the production definition** (no test profile, no test DNS, no sink), and uses what exists on the system:
   - all containers healthy; the audit script (E5-03) passes; the published ports are exactly the intended ones (by listing, not scanning);
   - a **TLS handshake** on port 25 shows the certificate for the right name, valid and with the full chain;
   - webmail answers on its port (through the terminator's address if the installer provides it: an optional argument tests the real HTTPS address, including the redirects, the cookie flags and the forwarded-protocol header handling);
   - `admin` health answers and the state is loaded, with no condition raised (from the check script);
   - **end-to-end smoke test** (optional, **explicit**, off by default): with a test **domain and mailbox** the installer designates (not created by the script), send a message to the mailbox on port 25 and see it arrive in the mailbox over the mailbox server, then log in to webmail and send a message to an address the installer provides, and report the result. The script **never creates or deletes** domains or mailboxes, and says what it needs.
   - the **DKIM** keys exist for each domain in the state and match the displayed DNS records (reading the key folder through `admin`'s own check or by running the key tool's check in the signer's container);
   - the **backup** status (informational): whether a backup exists.
9. The script prints a **report** that the installer can attach to the handover (checks, results, versions, digests).

### Part D: Testing the kit

10. Build a **test harness** that runs the kit against clean virtual machines or containers with the supported host settings, from a snapshot, and covers: a clean install (online); a clean install (offline, after E5-09); a re-run on an installed system; each preflight failure case; an interrupted install and its continuation; an install on a host with a **port conflict**; an install with a **wrong group number**; an install with an **expired certificate**; an install with `main` unreachable. The harness is used by E5-14 in CI where it can be (container-based) and by hand on the VMs where it cannot (host settings).
11. Run the scripts through a **script linter** and a **shell portability check** for the supported hosts' shell. Every script starts with a comment block (purpose, options, exit codes, what it changes) and uses safe settings (stop on errors, unset variables are errors).

## Acceptance criteria

- **P8 (part) PASS:** on a clean test host, `preflight.sh` followed by `install.sh` and `verify-install.sh` produce a working appliance with no manual step other than providing the environment file, the certificate, and the first-run setup in the browser.
- Each preflight check fails correctly for its condition, and **UNKNOWN is never reported as PASS**.
- Running `install.sh` twice leaves everything unchanged and non-destructive; an interrupted install continues correctly; no run removes data.
- `verify-install.sh` passes on a good installation and **fails with a clear message** for each of: a stopped container, a missing key, a wrong certificate, an unexpected published port, an unhealthy service.
- The scripts pass the linter, include the usage blocks, print no secrets (except the one generated password), and have dry-run modes where they change anything.
- The harness exists and its results are recorded in `docs/FINDINGS-E5.md`.

## How to test

```
install/preflight.sh --env /etc/contingency/.env
install/install.sh --env /etc/contingency/.env --dry-run
install/install.sh --env /etc/contingency/.env
install/install.sh --env /etc/contingency/.env                       # second run: nothing destructive
install/verify-install.sh --env /etc/contingency/.env --url https://webmail.example.test

# Failure cases
sudo systemctl stop <time sync service> ; install/preflight.sh | grep -i clock
nc -l 25 & install/preflight.sh | grep -i 'port 25'                  # in use
kill -9 <install.sh pid mid-way> ; install/install.sh --env ...      # continues
```

## Notes and pitfalls

- **Preflight must change nothing.** A script that "fixes" things while checking is a script nobody trusts on a client's host.
- `install.sh` must treat an existing installation as **someone's production system**. Never assume that anything it finds is disposable.
- A check that works in the lab and cannot run in a restricted environment (no outside network, no package tools) must degrade to WARN with the reason, not fail the install.
- The generated initial password is shown once. Make sure it is not written to any log, history file or output that is kept.
- Keep each script **small enough to be read and trusted**. If a script grows beyond a few hundred lines, split it into functions with their own tests.

## Outputs

`install/preflight.sh`, `install/install.sh`, `install/verify-install.sh`, the test harness, the table of check cases in `docs/evidence/E5-08/`, results for P8 (part).
