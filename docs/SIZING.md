# Host requirements and sizing

What machine the appliance needs, the host settings it depends on, and how
to size the disks for a client's own traffic. From ticket E5-07; the
measurements are in `docs/evidence/E5-07/`, the findings and decisions in
docs/FINDINGS-E5.md (E5-07).

Where a line says **pending: test host**, it was not measured on a real
Linux server (the tests ran on a laptop, in Docker-in-Docker "clean hosts").

## 1. Supported combinations

| | Supported | Tested |
|---|---|---|
| Operating system | Ubuntu 24.04 LTS, Debian 12, 64-bit (x86-64) | pending: test host (the clean hosts are the Docker-in-Docker image's own Alpine) |
| Docker Engine | 26.0 or later | **26.0.2** (oldest) and **28.3.3** (newest): install by restore of the 20-domain, 1000-mailbox state, every check passed (`versions.txt`) |
| Docker Compose | v2.24 or later (the `docker compose` plugin) | **v2.24.0** with Engine 26.0.2; **v2.39.2** with Engine 28.3.3 |

The minimum versions are the owner's decision (E5-07). Older engines ignore
the health checks' `start_interval` (Engine 25 and later), so the services
take longer to be reported healthy. Docker Desktop is for tests only.

## 2. The host

| | Minimum | Recommended | Why |
|---|---|---|---|
| Processors | 2 | 4 | Under the load profile (section 3) the appliance used under 0.1 processor on average; the busiest service peaked at 0.66 of one processor (`imap`, delivering a burst). Cold start on both: 16–17 s. |
| Memory | 2 GB | 4 GB | The five services together used under 300 MB at the peak (table below); the limits add up to 2 GB; the rest is the system and the file cache that keeps mail reads fast. |
| Disk, system and images | 10 GB | 20 GB | The images take about 2 GB; an upgrade keeps two releases for a while; container logs are capped at 50 MB per service (250 MB). |
| Disk, `mail` volume | from section 4 | | Grows with every message received, whether `main` is up or not. **Nothing deletes copies automatically.** |
| Disk, `queue` volume | from section 4 | | Grows only while `main` is down; must hold the longest outage the client plans for. |
| Other volumes | 1 GB together | | `config`, `dkim-keys`, `webmail-db`: a few megabytes at the 20-domain, 1000-mailbox limit. |

Memory and processors per service, measured during the load profile on the
clean host (15 minutes each, `main` up then down; `docker stats` every 15 s):

| Service | Processor, average / peak | Memory, peak with main up / down | Memory limit | Margin |
|---|---|---|---|---|
| admin | 0.3 % / 4.7 % | 19 MB / 23 MB | 256 MB | 11× |
| dkim | 0.8 % / 15.1 % | 17 MB / 18 MB | 256 MB | 14× |
| imap | 3.5 % / 65.7 % | 28 MB / 43 MB | 512 MB | 12× |
| mta | 2.3 % / 32.8 % | 44 MB / 125 MB | 512 MB | 4× |
| webmail | 0.0 % / 0.2 % | 27 MB / 27 MB | 512 MB | 19× |

(100 % is one processor. `main`, `sender-domain`, `dns`, `verify` are test
stand-ins and not part of the appliance.) The limits set in ticket E5-02 are
kept: each has a margin of at least 4 times the measured peak. The margin is
deliberate: the profile does not include webmail users or IMAP clients
(each adds a process of a few megabytes), and `mta`'s memory grows with the
queue (125 MB with 1000 queued messages; Postfix keeps at most 20,000 in
memory at once, so it is bounded). A limit that is too low restarts a
service under a peak; one that is too high only lets a runaway service use
more of the host before it is stopped.

Processes: the limits of E5-02 (admin 128, imap 512, dkim 128, mta 512,
webmail 256) were not reached. Open files: `imap` and `mta` have a limit of
65,536 set in the release definition (section 5).

## 3. The load profile

Agreed with the owner (ticket E5-07): 1000 messages an hour of inbound
traffic, a peak of 10 times (10,000 an hour) for five minutes, an average
message of 100 KB, 5 % of messages with an attachment of 2 MB. Run for 15
minutes with `main` up, then 15 minutes with `main` down (the owner chose
shorter runs than the ticket's hour; the results are per message and per
hour, so they extrapolate). The installation had 20 domains and 1000
mailboxes (the E5-06 large state); every message went to one of the 1000
mailboxes, chosen at random.

| | main up | main down |
|---|---|---|
| Messages sent / accepted | 995 / 995 | 995 / 995 |
| Bytes on the wire | 252.6 MB (254 KB average) | 252.6 MB |
| `mail` volume growth | 249.5 MB (251 KB per message) | 249.3 MB (251 KB per message) |
| `queue` volume growth | none | 257.6 MB (259 KB per message) |
| Files: mail / queue | +1092 / 0 | +995 / +1990 |
| Messages queued at the end | 0 | 995; delivered to `main` in **29 s** once it was back |

A 2 MB attachment is 2.8 MB on the wire (the encoding of attachments adds a
third). Network: the inbound traffic is the volume above (about 0.6 Mbit/s
at 1000 messages an hour, 6 Mbit/s during the peak); inside the host each
message crosses twice more (to `imap` for the copy, to `main`).

Apply and verification times of the admin service, at this size: 996 new
mailboxes applied and verified in 22 s (Epic 4, E4-15); restoring the
20-domain state took 30 s in all: files restored and checked 13 s, services
healthy 14 s, then the start reconcile ("nothing to fix") (Engine 26.0.2
clean host, `versions.txt`).

## 4. Disk: the formulas

Measured per message, after the services settled (`calib`, 200 plain
messages and 20 with an attachment, each case with `main` up and down):

| Message (size on the wire) | `mail`, per copy | `queue`, while main is down |
|---|---|---|
| plain, 101–104 KB | 105–107 KB | 113 KB |
| with a 2 MB attachment, 2866–2874 KB | 2870–2878 KB | 2920 KB |

So, for a message of `S` KB on the wire:

    mail per copy   ≈ S + 4 KB         about 1.1 files (the copy, plus indexes)
    queue per message ≈ 1.02 × S + 8 KB  2 files (the message and its record)

Every message is stored **twice** while `main` is down: once in the queue
(until `main` takes it) and once as the copy per recipient in `mail` (kept
until someone deletes it). With `main` up, only the copy stays.

With the client's numbers:

- `N` = messages received per day (all domains); `R` = average recipients
  among the appliance's mailboxes per message (1 if unknown); `S` = average
  size on the wire in KB (100 KB of text plus 2.8 MB for each message with an
  attachment of 2 MB, weighted by their share: 0.95 × 104 + 0.05 × 2870 ≈
  250 KB for the profile).

      mail growth per day   = N × R × (S + 4 KB)
      mail volume           = mail growth per day × days the copies are kept
      queue for an outage   = N × outage days × (1.02 × S + 8 KB)
      queue files (inodes)  = 2 × N × outage days

  Add 20 % for the file system's own needs and to stay out of the warning
  thresholds of the check script (20 % free) and of the free-space guard
  (E5-06).

**Tolerance.** The formulas, with the calibration figures, predict the
15-minute runs within **1 %**: `mail` 248.3 MB predicted, 249.5 MB measured
(−0.5 %); `queue` 258.4 MB predicted, 257.6 MB measured (+0.3 %).

For the profile (`N` ≈ 24,750 a day: 24 hours at 1000, plus one five-minute
peak a day; `R` = 1; `S` = 254 KB measured):

| Scenario | Queue | Queue files | Mail growth meanwhile |
|---|---|---|---|
| A one-day outage, normal load | 6.4 GB | 50,000 | 6.2 GB |
| A one-week outage | 45 GB | 350,000 | 43 GB |
| Worst case: an outage for the whole queue lifetime (100 days), one peak a day | 640 GB | 5 million | 620 GB |
| Bound: 100 days at the peak rate all the time (not a planned case) | 6.2 TB | 48 million | 6 TB |

**The `mail` volume is the larger cost.** At the profile it grows about
**6 GB a day, 2.3 TB a year**, outage or not, because nothing removes old
copies (a question for the owner: FINDINGS-E5, E5-07, change requests).
Size it for the days of copies the client keeps, and have users or the
client delete old copies; the check script warns at 20 % free.

**Inodes.** On ext4 with the default of one inode per 16 KB, a volume holds
far more files than these messages need (one per 125 KB in the queue, one
per 230 KB in the mail). Only if the average message were under about 32 KB
would the inodes run out before the space; then create the file system with
more (`mkfs.ext4 -i 8192`) or use xfs, which allocates them as needed.

## 5. Host settings

### Time

Required: the host clock synchronized (systemd-timesyncd or chrony).
Measured on the laptop with a clock moved by an offset (`clock.txt`):

| Clock | DKIM signatures of outgoing mail | The TLS certificate (renewed now) | Other |
|---|---|---|---|
| 10 minutes slow, 3 days slow | Accepted | **Not yet valid** for anyone who checks it against this clock; the appliance's own checks refuse it | Queue ages read short; logs out of order with other systems |
| 5 minutes fast | Accepted by both verifiers tested | Valid | |
| 10 minutes fast | **Refused by OpenDKIM** (a signature dated more than 5 minutes ahead), accepted by dkimpy | Valid | |
| 11 hours fast, 3 days fast | **Refused by both** | Valid | Queue ages read long |
| 91 days fast | Refused | **Expired** | Past the queue lifetime (100 days) the queue would expire, and every waiting message bounce (Postfix documentation; not run: pending: test host) |

So: a clock **minutes fast** already makes some receivers refuse the
appliance's signed mail; a clock **behind** makes a just-renewed certificate
"not yet valid". Relaying to `main` uses opportunistic TLS (it is not
refused for a certificate's dates). The status page and the journal show
times from the same clock.

Checks: `install/check.sh` warns when the host reports the clock as not
synchronized (`timedatectl`, or `chronyc` if present); the install check
(ticket E5-08) refuses to continue without it. To check by hand:
`timedatectl status` shows `System clock synchronized: yes`; to enable it:
`sudo timedatectl set-ntp true`.

### The container runtime

- **Log rotation at the daemon:** the release definition caps every service's
  logs (10 MB × 5 files, E5-02). Set the same default in
  `/etc/docker/daemon.json` for any other container on the host:
  `{"log-driver": "json-file", "log-opts": {"max-size": "10m", "max-file": "3"}}`,
  then `sudo systemctl restart docker`.
- **Live restore:** Docker's default (off); measured in section 6.
- **Storage driver:** `overlay2` (Docker's default on Ubuntu and Debian;
  Engine 28 and Docker Desktop may report `overlayfs`, the containerd
  snapshotter, which also works). Check with `docker info -f '{{.Driver}}'`.
  Nothing else was tested.

### Open files and memory

- Every service saw a limit of 1,048,576 open files on the engines tested.
  Some hosts start containers with a soft limit of 1024; Dovecot (one
  `imap-login` process serves up to 1000 connections) and Postfix need more
  than that with many clients at once. The release definition therefore sets
  **65,536** for `imap` and `mta`, independent of the host. Measured: with
  1024, Dovecot starts without a warning; the behavior with more than 1000
  simultaneous connections was not tested (not part of the profile).
- **Swap:** each service's swap limit equals its memory limit (E5-02), so
  swap on the host does not let a service grow beyond its limit. Swap on the
  host is fine. No overcommit setting was needed.

### File system

- **ext4 or xfs**, on a local disk (or a block device of the virtual machine),
  for every volume. Postfix relies on `fsync` and on file locking to keep a
  message it has accepted; Dovecot's mail store writes many small files.
- **Not supported for `queue` and `mail`: network file systems** (NFS, SMB/CIFS,
  cloud file shares). Their locking and `fsync` semantics differ; Postfix's
  documentation warns against a queue on NFS, and Dovecot needs special
  settings on it. Not tested; to test only if a client requires it.
- Mount options: the defaults. Do not use `nobarrier` or `data=writeback`
  (they trade the safety of accepted mail for speed).

### Disk encryption at rest

The queue holds up to 100 days of mail, the `mail` volume holds the copies,
the `dkim-keys` volume holds the signing keys: all unencrypted inside the
volumes. **The host disk must be encrypted** (the client's responsibility),
at least the file system holding Docker's data (`docker info -f
'{{.DockerRootDir}}'`, usually `/var/lib/docker`).

To check: `findmnt -no SOURCE -T /var/lib/docker` gives the device;
`lsblk -s -o NAME,TYPE <device>` lists a line of type `crypt` (LUKS) under
it when it is encrypted. On a cloud virtual machine, the provider's disk
encryption is shown in its console. Backups are encrypted by the backup
script itself (E5-06). Pending: test host.

## 6. A restart of the container runtime

Measured on a clean host whose daemon was stopped and started again while
the appliance ran (`daemon-off.txt`, `daemon-on.txt`):

| | live-restore off (Docker's default) | live-restore on |
|---|---|---|
| While the daemon is stopped | The services are stopped with it (the mail server ends cleanly); port 25 refuses connections | The services keep running (their processes stay); port 25 still refused connections from the host itself (the forwarding of a published port to `127.0.0.1` is done by a helper of the daemon) |
| After it starts again | The restart policy starts every service: **all healthy 8 s** after the daemon is back | Nothing restarts; reported healthy again within 30 s |
| Mail | Senders get no answer for the duration and retry (temporary); nothing accepted is lost; the queue resumes | Mail already accepted keeps moving (queue to `main`, copies to `imap`) |

**Decision: keep Docker's default (off).** A restart of the daemon (a
package upgrade) costs the time it is down plus about 8 s, and loses
nothing: mail not accepted stays with its senders, mail accepted is in the
queue volume. Live restore did not keep port 25 reachable in the test, so
its benefit for mail arriving is unproven; whether it keeps the port
reachable from the network (the forwarding rules of the firewall, not the
helper) is pending: test host. A client that already runs live restore can
keep it: nothing failed with it on. The check: `docker info -f
'{{.LiveRestoreEnabled}}'`.

## 7. Cold start

From `docker compose up` to every service healthy, on a clean host limited
to the minimum and the recommended size (`cold-2.txt`, `cold-4.txt`; three
runs each, the 20-domain, 1000-mailbox state):

| Host | Runs | Target (P1) |
|---|---|---|
| 2 processors, 2 GB | 17 s, 17 s, 16 s | 5 minutes: **PASS** |
| 4 processors, 4 GB | 16 s, 17 s, 17 s | **PASS** |

The time is set by the services' own health checks and start order (admin
waits for the others), not by the processors.

## 8. More users, longer outages

- **More mail per day:** the disk grows in proportion (section 4); the
  processors and memory measured leave a margin of 10 times or more at the
  profile, so a client at ten times the profile still fits the recommended
  host. Beyond that, measure.
- **One heavy sender:** Postfix accepts at most 60 connections a minute from
  one address (E5-04); a sender above that gets temporary refusals (421) and
  retries. Measured: a sender opening a new connection per message was
  refused 80 times in 200 at the peak rate; senders that reuse connections
  (as large senders do) were never refused.
- **Longer outages:** the queue is sized by the formula; the queue lifetime
  is 100 days (`maximal_queue_lifetime`), after which messages would expire.
- **More than 20 domains or 1000 mailboxes:** outside the tested range (the
  admin service refuses it, E4).
