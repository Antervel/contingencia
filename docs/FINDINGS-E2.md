# Findings — Epic 2 (dkim signing)

Running results and decisions of the `dkim` epic. Later tickets (E2-02 … E2-13) add
their sections here.

## E2-01: `dkim` container — image, foreground run, logs, health check (D1)

### Package check (ticket E2-01, step 1)

- The Debian package **`dkimpy-milter`** is installable from the Debian package
  archive in the release pinned for the prototype images (**Debian 13 "Trixie"**,
  tag `debian:trixie-slim`, see `docs/FINDINGS.md`).
- Exact version in Trixie: **dkimpy-milter `1.2.3-3`** (source `dkimpy` 1.2.3). Runtime
  Python packages pulled in: `python3-dkim` `1.1.8-2`, `python3-milter` `1.0.6-3`,
  `python3-dnspython` `2.7.0-1+deb13u1`, `python3-authres` `1.2.0-4`,
  `python3-nacl` `1.5.0-7`, `python3-cffi-backend` `1.17.1-3`; package dependency
  `adduser`; `python3` runtime.
- Package dependencies: `adduser`, `python3-authres`, `python3-dkim (>= 1.1)`,
  `python3-dnspython`, `python3-milter (>= 1.0.5)`, `python3-nacl`, `python3:any`;
  suggests `sendmail | postfix` (not installed; the image uses `--no-install-recommends`).
- No fallback G1 was needed: the package is available and installable from the pinned
  Debian release.

### Foreground run (D1, step 3)

- The milter runs **in the foreground by itself**: the `Milter.runmilter` loop keeps
  running until SIGTERM/SIGINT; there is no daemonize/background option in the package
  (the only command line is the config file plus `-P <pidfile>`).
- Container entrypoint (`dkim/entrypoint.sh`) starts the tiny log forwarder and then
  `exec`s the milter, so the **milter is the container's main process (PID 1)** and runs
  in the foreground.
- Stopping the container stops the milter within seconds, without SIGKILL: clean stop,
  container exit code 0 (measured ~0.3 s for the milter to exit on SIGTERM; `docker
  compose stop dkim` round-trip ~4.3 s including compose overhead).

### Privileges (D1, step 2 / notes and pitfalls)

- The milter starts as root and **drops privileges itself** after loading config/keys and
  before entering the milter loop (`UserID dkimpy-milter`).
- Package user: `dkimpy-milter` — uid **100**, gid **101** (group `dkimpy-milter`),
  home `/nonexistent`, shell nologin. The long-running process was verified
  unprivileged via `/proc/<pid>/status` (`Uid: 100`, `Gid: 101`) and process listing.
  This uid/gid is what Epic 2 (E2-03, key permissions) must rely on.

### Logging (D1, step 4)

- The package logs **only to syslog** (`Syslog yes`, default). There is no stdout/debug
  option in `dkimpy-milter` 1.2.3; runtime messages are additionally gated by the
  undocumented `debugLevel` setting (default `0`). Startup lines and errors go through
  syslog.
- Without a syslog daemon (absent from `debian:trixie-slim`) the messages were lost.
- Smallest working solution: tiny log forwarder — the `rsyslog` package, config
  `/etc/rsyslog.conf` (`module(load="imuxsock")`, `*.* /dev/stdout`), started by the
  container entrypoint before the milter, which is then `exec`'d as PID 1. No mail
  logging stack was added.
- Verified: `docker compose logs dkim` shows the rsyslogd start line and the milter
  startup line (`dkimpy-milter[1]: dkimpy-milter starting:1 user:dkimpy-milter`); a
  deliberate bad configuration line produced
  `dkimpy-milter[1]: dkimpy-milter: ERROR: Unknown name or name missing value
  "ThisIsNotAValidOption" in file "/config/dkim/dkimpy-milter.conf"` in the container
  logs ✓ (then the milter kept running with defaults for that item; unknown names are
  logged and skipped, not fatal).

### Network, health check (D1, steps 5-7)

- Configured `Socket inet:8892` → milter listens on `0.0.0.0:8892` inside the container.
- Not published to the host (no `ports:` entry in `compose.yaml`).
- From the `mta` container: `getent hosts dkim` → `172.18.0.2`, TCP connection to
  `8892` succeeded → **reachable on the private network** ✓.
- From the host: no listener on 8892 → **not reachable from the host** ✓.
- Health check: `test: ["CMD-SHELL", "bash -c 'exec 3<>/dev/tcp/127.0.0.1/8892'"]`
  (same pattern as the `mta` health check; `bash` installed in the image).
  - healthy while the milter listens ✓;
  - after stopping the milter process inside the container → health status
    **unhealthy** ✓;
  - after `docker compose restart dkim` → back to healthy in ~5 s.

### Restart behaviour (D1, step 9)

- `docker compose restart dkim` → container returns to **healthy within ~5 s**
  (restart itself ~4 s; polling until healthy returned after ~5 s).
  Recorded here because it matters for E2-08.

### Placeholder configuration (step 6)

- `prototype/config/dkim/dkimpy-milter.conf` (mounted read-only at `/config/dkim/`):
  `Syslog yes`, `SyslogFacility mail`, `UMask 007`, `Mode sv`, `Socket inet:8892`,
  `PidFile /run/dkimpy-milter/dkimpy-milter.pid`, `UserID dkimpy-milter`,
  `InternalHosts 127.0.0.1`.
- The milter **did not refuse to start** without a signing domain and key; it started,
  bound the socket and kept running. Therefore no harmless dummy domain/key was needed
  for E2-01 — the placeholder config is sufficient to get a running container. Signing
  configuration (Domain/KeyFile or SigningTable/KeyTable) arrives in E2-02/E2-03.

### Operational notes from the run

- During restart testing the container failed to start twice with pid-file conflicts
  (`rsyslogd: pidfile '/run/rsyslogd.pid' and pid 7 already exist`, milter: pid file
  exists). The entrypoint now removes stale pid files
  (`rm -f /run/dkimpy-milter/dkimpy-milter.pid /run/rsyslogd.pid`) before starting, and
  the hardened image came back to a healthy state on rebuild.
- The milter process listing shows exactly two processes: the milter (PID 1) and the
  rsyslogd forwarder (its child, PID < 10). Nothing else runs in the container.

### Result of hypothesis D1

- **D1: PASS** — the Debian package of dkimpy-milter installs and runs as a foreground
  process in the container, drops privileges, and its logs reach the container output.

## Outputs

- `dkim/Dockerfile`, `dkim/entrypoint.sh`, `prototype/config/dkim/dkimpy-milter.conf`,
  `prototype/config/dkim/rsyslog.conf`, `compose.yaml` (`dkim` service added), this
  findings file.

## Next tickets

- E2-02 / E2-03: replace the placeholder milter configuration with the real signing
  setup (multi-domain / key table) and key handling; the package ships no interactive
  key generator (`dkim-genkey`), only the milter plus the `dkimsign` / `dkimverify`
  helpers, so the key generation procedure must be settled in E2-03.
