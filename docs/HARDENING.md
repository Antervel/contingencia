# Container hardening (ticket E5-03)

The rules each container of the production definition (`compose.release.yaml`)
follows, the reason for every privilege it keeps, and the exceptions. The
audit script `install/audit-hardening.sh` checks the **running** stack against
exactly these rules; its expected values are the tables below (change both
together). Its tests (`install/tests/test-audit.sh`) break each rule and show
the audit fails.

Method: start from nothing (all capabilities dropped, read-only root, no new
privileges) and add back only what a container measurably fails without,
with the failing operation written down. Verified with the start from empty
volumes, the health checks, the whole scenario suite, the webmail smoke test
(`prototype/tests/e5-03/webmail-smoke.sh`) and the drills of E5-02.

## 1. What is the same for all five

| Rule | Value |
|---|---|
| Capabilities | `cap_drop: [ALL]`, then the per-container list below (Docker's default set has 14; see the count per container) |
| New privileges | `no-new-privileges:true` (set-user-ID programs gain nothing) |
| Root file system | read-only; only the listed memory file systems are writable |
| System call filter, access profile | Docker's defaults, never disabled (`unconfined` is refused by the audit) |
| Privileged, host network / process / IPC space, devices | none |
| Docker socket | `admin` only |
| Networks (E5-05) | each container only on the networks of the containers it talks to; `mailbox` and `signing` internal; only `mta` reaches the outside (docs/NETWORK.md, section 4); checked by the audit |
| Memory | limit with `memswap_limit` equal to it (no swap beyond the limit) |
| Processes | `pids_limit` per container |
| Open files | 65,536 for `mta` and `imap`, set in the definition (E5-07): the runtime default was 1,048,576 on the engines tested, but some hosts give containers 1024, below what Dovecot (1,000 clients per service) and Postfix need under load; the other services keep the default; checked by the compose test |
| Logs | `json-file`, 10 MB × 5 files |
| Restart | `unless-stopped` |
| Images | pinned: release tag (preflight refuses `latest`) or digest |

## 2. Per container

### admin

| | Value | Reason |
|---|---|---|
| Capabilities | none | Runs as `9999:9999`, listens on 8080 (no low port), writes only its volumes. |
| Removed | all 14 of Docker's default set | |
| User | `9999:9999` | |
| Writable paths | `/tmp` (16 MB) | Scratch space of the runtime; the state and keys are on volumes. |
| Processes | 128 | One process, a thread pool. |
| Mounts | config volume (rw), keys volume (rw), Docker socket (rw), secrets folder (ro, bind) | It writes the state, the generated files and the keys; it controls the other containers. |

**The Docker socket is effectively root on the host.** Hardening `admin` is
defence in depth only: anyone who controls the admin process controls the
host. The controls that matter are around it: the fixed list of commands it
may run in the other containers (E4-05), input validation of every form, the
interface published on an internal address only, and the security review
(E5-11).

### imap (Dovecot)

| | Value | Reason |
|---|---|---|
| Capabilities | `CHOWN DAC_OVERRIDE SETGID SETUID SYS_CHROOT` | Started from the set Dovecot's master keeps for itself (seen in `/proc/1/status` before hardening), then each one removed in turn. SETUID/SETGID: the login, auth and mail processes switch to `dovenull`, `dovecot` and the mail user 5000. SYS_CHROOT: the login processes run in a chroot. CHOWN ("fchown() failed for /run/dovecot/login: Operation not permitted" without it) and DAC_OVERRIDE: the master creates its sockets under `/run/dovecot` for other users, and the fixed helpers `delete-mailbox` and `list-mailboxes` (run as root by `admin`) read and remove mail folders owned by user 5000, mode 0700. NET_BIND_SERVICE is not needed: Docker sets the unprivileged port start to 0 in the container. |
| Removed | 9 of the default 14: AUDIT_WRITE FOWNER FSETID KILL MKNOD NET_BIND_SERVICE NET_RAW SETFCAP SETPCAP; KILL: see section 3 | |
| User | root at start (exception) | The master must start as root to switch users; every process that serves a network request (`imap-login`, `imap`, `lmtp`, `auth`) runs as a normal user. Dovecot's internal `anvil`, `config` and `log` processes stay root (its defaults); they serve no network connection. |
| Writable paths | `/run/dovecot` (8 MB), `/var/lib/dovecot` (8 MB), `/tmp` (16 MB) | Sockets and pid file; Dovecot's state (instance list); scratch. Mail is on the mail volume. |
| Processes | 512 | One process per IMAP session plus the services; sized for the E4 scale test, to be finalised by E5-07. |
| Mounts | config volume (ro), mail volume (rw) | |

### dkim (dkimpy-milter)

| | Value | Reason |
|---|---|---|
| Capabilities | `CHOWN DAC_READ_SEARCH SETGID SETUID` | SETUID/SETGID: the milter switches from root to `dkimpy-milter` after start (and the health check reads the keys as that user with `runuser`). DAC_READ_SEARCH: the milter loads the signing keys (owner 9999, mode 0640) **as root, before** it switches user, and it drops its supplementary groups when it switches; read-only bypass, narrower than DAC_OVERRIDE (tried first without it: "Permission denied: …/client.test.key"). CHOWN: the milter writes its pid file as root and gives it to its user ("Operation not permitted: …/dkimpy-milter.pid" without it). |
| Removed | 11 of the default 14: AUDIT_WRITE DAC_OVERRIDE FOWNER FSETID KILL MKNOD NET_BIND_SERVICE NET_RAW SETFCAP SETPCAP SYS_CHROOT; DAC_READ_SEARCH (not in the default) is added instead of the broader DAC_OVERRIDE | |
| User | root at start (exception) | The entrypoint starts the log forwarder and the milter, which switches to `dkimpy-milter`; only the milter serves the network (port 8892, inside the private network). The log forwarder (`rsyslogd`) stays root: it only reads `/dev/log` and writes to the container output. |
| Writable paths | `/run` (8 MB), `/var/spool/rsyslog` (1 MB), `/tmp` (16 MB) | Pid files, the start-up copy of the loaded key table, the generated no-key configuration (E5-01); the log forwarder's work folder; scratch. |
| Processes | 128 | Two processes and the milter's threads. |
| Mounts | config volume (ro), keys volume (ro) | |

### mta (Postfix)

| | Value | Reason |
|---|---|---|
| Capabilities | `CHOWN DAC_OVERRIDE FOWNER SETGID SETUID SYS_CHROOT` | SETUID/SETGID: the daemons run as `postfix` ("Postfix integrity check failed" without them). SYS_CHROOT: `smtpd`, `smtp` and the other daemons run chrooted in the queue folder ("chroot(/var/spool/postfix): Operation not permitted"). CHOWN and DAC_OVERRIDE: on a **new** queue volume the start check fails without either ("Postfix integrity check failed"; `docs/evidence/E5-03/mta-fresh-queue.txt`): it gives the queue folders to `postfix`/`postdrop` and, as root, reads and writes the private folders owned by `postfix` (mode 0700). FOWNER: when a queue folder is missing (a partial restore, a damaged volume), the start check re-creates it and then sets its mode as root on a folder now owned by `postfix`; without FOWNER the start succeeds but the folder stays mode 0755 instead of 0700 (queue files readable by every user of the container). These three are not used on a start with an existing, intact queue, which is why the first removal test (`cap-minimum.txt`) did not show them. NET_BIND_SERVICE: not needed (unprivileged port start 0). |
| Removed | 8 of the default 14: AUDIT_WRITE FSETID KILL MKNOD NET_BIND_SERVICE NET_RAW SETFCAP SETPCAP; KILL: see section 3 | |
| User | root at start (exception) | The master must start as root; every process that serves a network request (`smtpd`, `smtp`) runs as `postfix` in a chroot. |
| Writable paths | `/etc/postfix` (4 MB), `/var/lib/postfix` (8 MB, owner postfix), `/tmp` (16 MB) | `/etc/postfix`: filled from the image's copy at each start (`mta/start`); the appliance settings are applied into it with `postconf` at start and at each change of settings (`apply-settings reload`). A change made by hand in the container is therefore lost at the next restart, which is intended. `/var/lib/postfix`: the master lock and the TLS session cache. The queue is on the queue volume. |
| Processes | 512 | Up to 100 processes per service type (`default_process_limit`) and the master. |
| Mounts | config volume (ro), queue volume (rw), the TLS folder (ro, bind: `mail.pem` with the key and its chain, optional `main-ca.pem`) | A folder, not single files, so that a renewal by rename is seen (docs/MAIL-TLS.md). Only `mta` mounts it. Root reads the 0600 key file of another owner through `DAC_OVERRIDE`. |

### webmail (Roundcube)

| | Value | Reason |
|---|---|---|
| Capabilities | `CHOWN SETGID SETUID` | SETUID/SETGID: the Apache workers run as `www-data`, and the start script creates the database as `www-data` ("setpriv: setresuid failed" without them). CHOWN: the start script gives the database folder and file, and the temporary folder, to `www-data` (the volume is created root-owned; an existing file from the old entrypoint is root-owned). |
| Removed | 11 of the default 14: AUDIT_WRITE DAC_OVERRIDE FOWNER FSETID KILL MKNOD NET_BIND_SERVICE NET_RAW SETFCAP SETPCAP SYS_CHROOT; KILL: see section 3 | |
| User | root at start (exception) | Apache's master starts as root; the workers that serve requests run as `www-data`. |
| Writable paths | `/run` (8 MB), `/tmp` (64 MB) | Apache's pid and lock files and the session key of this start (`/run/roundcube`); PHP uploads and Roundcube's temporary folder (attachments up to the message size limit, 10 MB by default). |
| Processes | 256 | Apache prefork workers. |
| Mounts | database volume (rw); the appliance's configuration folder, `config.inc.php`, the Apache site, the start script and the PHP settings (all ro, bind) | |

The image's own entrypoint is **not** used: it copies Roundcube into
`/var/www/html` and rewrites it at every start (`installto.sh`, `composer
install`), and generates the configuration there, which a read-only root
forbids. `webmail/start.sh` replaces it: it makes the session encryption key
of this start (memory only: a webmail restart signs the users out), creates or
updates the database schema as `www-data`, makes the database file private
(the image's default was world-writable, mode 0646, found in E5-02), and
starts Apache. Apache serves Roundcube directly from the image's read-only copy
(`webmail/apache-site.conf`, same rules as the image's site: no `.htaccess`,
no listing), and refuses the web installer.

## 3. KILL was tried and removed

The masters of Dovecot, Postfix and Apache hold KILL by default, to signal
children that run as other users. Without it, root in the container indeed
cannot signal them (`kill -0` from root to Dovecot's `auth` and `stats` and
to the Apache workers: "Operation not permitted"). Yet nothing measurably
fails: the start, the health check, mail flow, a Dovecot reload, an Apache
graceful restart, idle connections over 150 s, and a stop (exit 0 in 3 s)
all work, because these servers steer their children through pipes, and the
children exit when their master exits. Following the rule "no capability
without an operation that needs it", KILL is removed from all three. What to
watch: a message such as `kill(…) failed: Operation not permitted` in a
Dovecot, Postfix or Apache log means a case not covered here, and KILL goes
back to that container with the operation named.

A consequence for tests and emergencies: root in a `docker exec` shell has the
container's capabilities only, so it can no longer signal processes of other
users, nor change the mode of files it does not own. The commands of the
operator guide do not need either. A test or an expert intervention that does
uses `docker exec --privileged` (that one command gets every capability; the
container keeps its own). The E5-02 health-break test is written that way.

## 4. Exceptions (checked as exceptions by the audit)

| Exception | Containers | Why | Compensating control |
|---|---|---|---|
| Starts as root | imap, dkim, mta, webmail | Their master process switches users; the network-facing processes run as normal users | Minimal capabilities, no new privileges, read-only root |
| Docker socket | admin | It controls the other containers (the design of E4) | Fixed command list, validation, internal address, review (E5-11) |

No container needs the no-new-privileges option off, and every container has a
read-only root. The audit fails if an exception is widened (a capability
added, a mount added, a user changed) or if a rule is weakened.

## 5. Environment

Each container gets only its own variables (E5-01, evidence
`docs/evidence/E5-01/container-env.txt`); no secret is a variable.

## 6. Images

| Image | Before E5-03 | After | Removed |
|---|---|---|---|
| admin | 146 MB | 130 MB | `ca-certificates` (no TLS client), explicit `bash` (part of the base anyway) |
| dkim | 205 MB | 181 MB | `iproute2`, `procps` (prototype debugging tools), explicit `bash` |
| mta | 199 MB | 184 MB (198 MB from E5-04) | `dnsutils` (unused). E5-04 adds `ca-certificates`, which brings `openssl`: the system authorities for verifying `main` (docs/MAIL-TLS.md, section 4) |
| imap | 215 MB | 205 MB | nothing (only the three Dovecot packages) |
| webmail | upstream, pinned by digest | unchanged | — |

"After" is a fresh build (base pulled again, no layer cache), which also
brings the base's current packages; the smaller sizes come from both.

Kept on purpose: the Debian base with its shell, `coreutils` and the package
manager files (removing `dpkg`/`apt` from a Debian image is fragile), because
the operator guide's emergency chapter runs `tail`, `rm`, `postqueue`,
`doveadm` and the helpers inside the containers. The trade-off is recorded:
a smaller image (a static base for `admin`) would remove most scanner
findings but leave no tool for an emergency.

**Updates.** The images are rebuilt on every push to the main branch (E1-13),
so a fixed Debian package arrives with the next build. Proposal for the owner
(open decision): a release's images must not be older than **30 days**; the
pipeline rebuilds weekly from a schedule and the scan (below) reports new fixes.

**Bill of materials and scan** (`release/sbom-scan.sh`, pinned Syft and Grype):
an SPDX file per image, a findings list and a list of the findings with a fix.
Report-only by default; `SCAN_BLOCKING=high` or `critical` makes a release
fail when a finding of that severity has a fix available (the owner's decision;
see `docs/FINDINGS-E5.md`, E5-03, for the current results and the accepted
findings).

## 7. The audit

```
sh install/audit-hardening.sh --env .env        # PASS/FAIL per rule, exit = failures
```

Read-only: it uses `docker inspect` and `docker ps` only and prints no value
of any variable or file. It checks, per container: capabilities (drop and the
exact added set), no new privileges, security profiles not disabled, read-only
root and the exact writable paths, the user (or the root exception), process
and memory limits, the exact mount list, the Docker socket only in `admin`,
privileged mode, host namespaces, devices, the published port and its address
(compared with the settings file), log limits, restart policy, pinned image;
and that the project has no other container. On a stack started with the test
overlay it reports the overlay's extra ports and services, as it should; the
pipeline audits the production definition alone.

## 8. Backup helper containers (ticket E5-06)

`install/backup.sh`, `restore.sh` and `check-space.sh` read and write the
volumes through short-lived helper containers made from the appliance's own
`imap` image (no other image is pulled). Each runs with no network, a
read-only root, every capability dropped except `CHOWN DAC_OVERRIDE
DAC_READ_SEARCH FOWNER` (to read and restore files of every owner, keeping
owners and modes), the label `contingency.backup-helper=1`, and the Compose
project and service labels **blanked**: the image carries them, and without
the blanking admin could take a helper for a service container (finding F1)
and the audit would count it as an extra container of the project. The
volumes are mounted read-only for every read.
