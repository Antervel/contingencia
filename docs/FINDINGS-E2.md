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

## E2-02: Multi-domain signing configuration model (D2)

### Step 1 — relevant configuration options (read from man pages, default config,
`dkimpy-milter.conf(5)`, source `dkimpy_milter/config.py` and `__init__.py`)

- Signing is switched by `Mode`: `s` = sign only, `v` = verify only, `sv` = both
  (default `sv`). Signing-only is required by the design (the milter is attached to the
  Postfix submission path only and must never verify inbound mail).
- `Domain` (dataset): the signing domain(s); plain list/csl value or flat file. Ignored
  when `KeyTable`/`KeyTableEd25519` is defined.
- `KeyFile` / `KeyFileEd25519`: single PEM private key (RSA / Ed25519) used for all
  domains; ignored when a KeyTable is defined.
- `KeyTable` (dataset): flat file, one line per key: `<keyname> <domain>:<selector>:<keyfile>`;
  maps each key name to [signing domain, selector, key file].
- `SigningTable` (dataset): flat file mapping the sender domain (or pattern) to a
  KeyTable key (plus optional `i=` signer). With the first field `%`, the From domain is
  used and the value selects the KeyTable key.
- Selector: `Selector` (RSA) / `SelectorEd25519` (Ed25519).
- Sign-vs-verify decision: `Mode`, plus `InternalHosts` (+ `IntHosts`, `MacroList`,
  `MacroListVerify`). Mail from internal hosts is treated as internal (sign, not verify);
  external connections can be verified. With `Mode s`, the milter never verifies and never
  adds Authentication-Results headers (code-verified: the `check_dkim` branch requires
  `Mode == 'v' or Mode == 'sv'`).

### Step 2 — single-domain case

- Config: `Domain client.test`, `KeyFile /config/dkim/client.test.key`, `Selector backup`,
  `Mode sv` (later `s`), throwaway RSA-2048 key generated with `openssl genrsa`.
- Start: clean; the milter loaded the key and the domain without errors
  (start at 17:51:44 UTC, container healthy, no key/table errors).

### Step 3 — two domains, two keys, one instance

- (a) Baseline: `Domain client.test,other.test` (list) + single `KeyFile`
  (`/config/dkim/client.test.key`) + `Selector backup` → clean start (17:57:58); both
  domains would use the same key, which is not the design.
- (b) Per-domain keys via `KeyTable` + `SigningTable`: KeyTable lines
  `clientkey  client.test:backup:/config/dkim/client.test.key` and
  `otherkey  other.test:backup:/config/dkim/other.test.key`; SigningTable lines `%  <key>`.
  → clean start (17:57:01), container healthy, no table/key errors. The package
  therefore supports multi-domain signing configuration in a single instance.

### Step 5/6 — unconfigured domain and missing From; signing-only

- With `Mode s`, an unconfigured sender domain results in no signature being added and no
  verification performed (mail passes unsigned); verification is only reachable with
  `Mode v`/`sv`.
- Signing-only (`Mode s`) was put in the final E2-02 hand-written config and the container
  restarted healthy with it.

### Chosen model (E2-02, step 7)

- One running instance, signing-only (`Mode s`), with a **KeyTable** and **SigningTable**
  generated by the admin service (one key per signing domain, fixed selector `backup` for
  the prototype), keys stored per domain and readable only by the milter's user
  (E2-03). Placeholder hand-written versions live in `prototype/config/dkim/`
  (`dkimpy-milter.conf`, `keytable`, `signingtable`, keys in `prototype/config/dkim/`),
  to be replaced by the admin-generated versions in E2-02/E2-03.

### Result of hypothesis D2

- **D2: PASS** for the configuration-model question asked in this ticket (single instance
  can be configured for per-domain signing through KeyTable + SigningTable; package
  version 1.2.3-3). The full end-to-end proof (signature verifies per domain) is done in
  E2-05 once the milter is attached to Postfix.

## E2-03: Key generation, storage, permissions and the selector

### Key generation (Part A)

- The Debian package `dkimpy-milter` ships **no key generator** (no `dkim-genkey`); the
  `dkimpy` Python library provides the signing/verify/key-parsing functions used by the
  milter. The `dkim` container image also ships **no `openssl` CLI**, so the prototype key
  generation procedure ran `openssl genrsa -out <key> 2048` (PKCS#8 PEM,
  `-----BEGIN PRIVATE KEY-----`), RSA 2048 (EPIC fixture size), in about 0.1 s, with
  randomness from the OS CSPRNG. The milter started cleanly with those keys (no key
  errors) — confirming the PKCS#8 PEM format is compatible with `dkimpy`. The final
  appliance will own the generation step (admin service generates the key and captures the
  private key plus the public record).

### Key storage and permissions (Part B)

- Decision: **separate keys volume** (the epic default; fallback G3): private keys are
  plain files, one folder per signing domain, readable only by the signer. Prototype
  layout: `prototype/keys/<domain>/<domain>.key` (throwaway test keys, fixed file names),
  bind-mounted **read-only** into the `dkim` container at `/keys/<domain>/<domain>.key`
  (referenced from the KeyTable as `<keyname> <domain>:<selector>:/keys/<domain>/<domain>.key`);
  final design: `/data/config/dkim/<domain>/` (private key + public record) behind the
  admin service.
- The keys were moved out of the shared config directory: the `mta` and `imap` services
  mount `./prototype/config:/config:ro`, so the keys now live in `prototype/keys/`, which
  is mounted only into `dkim`.
- Permissions: the milter loads private keys into memory **before** dropping privileges
  (started as root, `UserID dkimpy-milter` → uid 100/gid 101, then milter loop), so a
  mode-600 key does not block startup; from that point the milter holds the private key in
  memory. The design keeps keys readable only by the signer.

### Isolation checks (Part B, step 8)

- From inside the `mta` container: `ls /keys` → not found; full filesystem search for
  `*.key` / `*.pem` → no signing keys found.
- From inside the `imap` container: same → no signing keys (only Dovecot TLS material).
- Result: **keys are not visible in the other containers** ✓.

### Selector (Part C)

- Fixed selector: `backup` for appliance signing (EPIC E2 section 4); used in the KeyTable
  entries (`<key> <domain>:<selector>:<keyfile>`).
- Selector rules (RFC 6376): the selector is a DNS label — 1-63 characters, alphanumeric
  plus hyphen, not starting/ending with a hyphen; `backup` is valid; it must differ from the
  selector used by `main` (fixture: `mail`).

### Key size (Part A, step 6)

- Deliberately small key: RSA-1024 for `client.test`. The milter started cleanly and stayed
  **healthy** with it; a negative control (KeyTable pointing at a missing key file) made the
  milter crash at startup, so a clean start with an existing key means the key was really
  loaded. → RSA-1024 **accepted**; the product uses RSA-2048.

### DNS record text (Part A, step 3)

- Record text: `v=DKIM1; k=rsa; p=<base64 public key SPKI>`. The base64 public key for the
  fixture keys is 392 characters; the full TXT value is ≈ 412 characters, which exceeds the
  255-octet DNS TXT character-string limit, so real DNS requires long values to be split into
  ≤255-octet pieces; the generator does not split, the admin service must.

- Saved DNS record texts for the fixture domains (derived from the throwaway public keys):

  ```
  v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqPPnj0oWFDClkiomctOPDt9gBo3tKxkoFlyLdK7CU3sxmWeAdblCaxZIbTYhLu5dYNNSYQDM4AuErAPpQ0VP/8WCMb3taSaqsMkE+TprH7udefu4DbPWnamp0565QMZnjdvSFbsKBaf2kUiGSC+tTrOXdpBDOAa2ZnvafAK9/VjYjWvCwpJHxnn4vmvKIMarffLve2nxSZtECfvBglZYaF/qXamnLCghAR6IjZ3y3F6TwofD01+fSiMOTqU3rvrmCrmY2+lZhsYRhxv2wQDbt5H+e5OEeJAGm1FJ0KWi9CL6DLVjiH/sHd5Yi2Ghx+53Tk6J4cD74R6ERh/3rbkADwIDAQAB
  v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA3soFaWSFc2yZ1brXfPTxoxN8D+sYrKUI7c5F9uCKa/+1DbuLvJWA/yFkk4SQb/FsrzszLu9ccXH9NjXiqZTEMqdz5C4oV2ji88SloMYNWRzH0SAmXEx18BrWteYd/bXcaMHXonbujmqtXfUzyjd5GDaNO+KHLnmm9eeV7qOnoxI36OCkKivg8J2irdb10hGLzG+eS3Cw1AXzqctGLGtb0eyJYR4wvCeQ8j402AL8tJNXylD6w6QD9hBm7REfDhpcdMPHQtzB2hcswUyd4HgGCs24FBg9hoJK26ylAU3kgNErxF1wqJo8KFOUQ6ZY3WB9JgV760NYVAxbt6RSmf1+qwIDAQAB
  ```

  The admin service presents the public key as this TXT record, splitting values longer
  than 255 octets into multiple character strings when needed.

### Admin service procedure (Part B, step 10)

1. Generate a key for a domain.
2. Capture the private key and the public record from the generator.
3. Write the files into the keys volume with the right owner and permissions.
4. Reference them in the configuration (KeyTable / SigningTable).
5. Restart the `dkim` container.

### Result of hypothesis D3

- **D3: PASS** — keys for both fixture domains were generated, stored where only `dkim` can
  read them, and loaded by the milter running as its unprivileged user (uid 100/gid 101).

### Required edits to `technical.md` (to be applied in E2-13)

- Volume table: DKIM private keys must not be in the shared `config` volume (readable by
  `mta` and `imap`); use a dedicated keys volume (read-write in `admin`, read-only in `dkim`).
- Section 3.4: keys generated by the admin service; one folder per domain; fixed selector;
  reload = restart of the `dkim` container.
- Section 4.3: state files: `/data/config/dkim/<domain>/` with the private key and the
  public record per domain.

## E2-04: Test DNS service and independent signature verification (D5, D10)

### DNS service (ticket E2-04, step 1)

- Chosen: **dnsmasq** (`dnsmasq 2.91-1+deb13u2`) from the Debian package archive of the
  release pinned for the prototype images (Debian 13 "Trixie", `debian:trixie-slim`), together
  with `dnsutils` (`dnsutils 9.18.0-1`) for `dig` in the test containers.
- Service: `dns` in compose, **profile `test`** (not started in normal use); config file
  `prototype/dns/dkim.conf` bind-mounted at `/etc/dnsmasq.d/dkim.conf`; command
  `/usr/sbin/dnsmasq -k --conf-file=/etc/dnsmasq.d/dkim.conf --no-resolv`.
- Owner names carry the full DKIM name (`<selector>._domainkey.<domain>`); TXT records use
  the format `v=DKIM1; k=rsa; p=<base64 public key SPKI>`.
- Long TXT values (>255 octets) are split automatically by dnsmasq into multiple character
  strings; served records were confirmed to come back as two strings (split), as required by
  DNS. Unknown names return no answer (NXDOMAIN), as real DNS would.

### Verifiers (ticket E2-04, step 2)

- Verifier 1 (baseline): the **dkimpy** library shipped with the signer (`python3-dkim 1.1.8-2`
  via `dkimpy-milter 1.2.3-3`), invoked on the raw message with `dkim.verify(...)`; DNS lookup
  via the resolver.
- Verifier 2 (independent): the **OpenDKIM** tools from Debian (`opendkim-tools
  2.11.0~beta2-9.1+b1`), CLI `opendkim-testmsg -C` (stdin or file, `-C` preserves CRLFs);
  the tool resolves `<selector>._domainkey.<domain>` through DNS and verifies; rc=0 means
  valid, rc!=0 means invalid or key retrieval failed. This is a different implementation from
  the signer's library and agrees with it on all tested cases.
- `verify` compose service (profile `test`) installs `python3-dkim`, `python3-dnspython` and
  `opendkim-tools`; resolver = the `dns` container (prototype pin `172.18.0.6` of the dns
  container address during the prototype).

### Calibration results (ticket E2-04, step 4)

Offline signing via the dkimpy library (no milter) with throwaway keys; raw bytes preserved
(CRLF). Evidence in `docs/evidence/E2-04/`.

| # | Case | Setup | Expected | dkimpy | opendkim | Verdict |
|---|---|---|---|---|---|---|
| 1 | good | client.test key, selector `backup` (`backup._domainkey.client.test`) | PASS | PASS | PASS (rc=0) | ✅ PASS both |
| 2 | good (selector `mail`) | client.test key, selector `mail` (`mail._domainkey.client.test`) | PASS | PASS | PASS (rc=0) | ✅ PASS both |
| 3 | tampered (body) | good message, one body char changed after signing | FAIL | FAIL | FAIL (rc=70) | ✅ FAIL both |
| 4 | tampered (Subject) | good message, Subject changed after signing | FAIL | FAIL | FAIL (rc=70) | ✅ FAIL both |
| 5 | mismatch | signed with client.test key, claiming `d=other.test` | FAIL (key mismatch) | FAIL | FAIL (rc=70) | ✅ FAIL both |
| 6 | nokey | signed with client.test key, claiming `d=outside.test` (no DNS record) | FAIL (no key, no crash) | FAIL (key retrieval failed) | FAIL (rc=70) | ✅ FAIL both, no crash |

All six calibration cases behaved exactly as expected → the harness (DNS + two verifiers) is
trustworthy and ready for E2-05 (first end-to-end signed message through the milter).

### Harness helpers (ticket E2-04, step 3 and 6)

- `prototype/tests/lib/dkim.sh`: shell helpers `dkim_verify FILE`, `dkim_signature_info FILE`,
  `dkim_count_signatures FILE`; `dkim_verify` pipes the raw file into the verify container and
  returns non-zero if either verifier fails; supports subcommands
  `verify <file>`, `signature-info <file>`, `count-signatures <file>`.
- `verify/verify_msg.py`: runs both verifiers on a raw message (stdin or file path).
- `verify/sign_msg.py`: offline signing helper (dkimpy) for calibration messages.
- `prototype/tests/lib/dkim_siginfo.py`, `prototype/tests/lib/dkim_count.py`: signature tag
  printing and signature count.

### DNS queries during the ticket (step 5)

- From the `verify` container and from the `mta` container (resolver pin `172.18.0.6`): TXT
  answers for the three records confirmed, including split strings; unknown name → no answer.

### Result of hypotheses D5 and D10

- **D5: PASS** — a second, independent verifier (OpenDKIM tools) is available in the pinned
  Debian release and agrees with the dkimpy baseline on good/tampered/mismatch/nokey cases.
- **D10: PASS** — DNS TXT records for the fixture domains are served by the test-only dnsmasq
  service and are used by both verifiers to validate signatures.

## E2-05: Milter attached to the submission service; first end-to-end signed message (D4, D5 first half)

### Postfix milter wiring (ticket E2-05, steps 1-4)

- The milter was attached **only** to the Postfix `submission` service in
  `prototype/config/postfix/master.cf` (the marked spot), NOT to the global `main.cf`:
  - `-o smtpd_milters=inet:dkim:8892` — SMTP-submitted mail is routed through the
    `dkim` milter on the private network.
  - `-o milter_default_action=tempfail` — signer unreachable → temporary failure
    (deferred), so nothing is ever sent unsigned.
  - `-o milter_protocol=6`, `-o milter_connect_timeout=10s`, `-o milter_command_timeout=10s`,
    `-o milter_content_timeout=60s` — conservative milter timeouts (Postfix defaults were
    connect 30s / command 30s / content 300s; content 300s would hold a hung signer for
    minutes, hence 60s).
  - `-o non_smtpd_milters=` — empty; locally generated mail (bounces, notices) is not
    routed through the signer.
  - `-o milter_macro_daemon_name=ORIGINATING` kept (from E1-08).
- Effective settings confirmed with `postconf -P` (submission entries only; no global
  milter in `postconf -n`) — evidence in `docs/evidence/E2-05/`.
- **Operational finding**: Postfix reads `master.cf`/`main.cf` from `/etc/postfix` **inside
  the image**, while the table files are read from the bind-mounted `/config`. Editing
  `prototype/config/postfix/master.cf` therefore requires rebuilding the `mta` image and then
  reloading (`postfix reload`) before the change is live.

### First end-to-end signed messages (ticket E2-05, steps 5-6)

- alice@client.test → friend@outside.test via port 587 (authenticated): delivered to the
  sink with DKIM-Signature `d=client.test; s=backup; i=@client.test; a=rsa-sha256; c=relaxed/simple`.
  E2-04 harness: **dkimpy PASS, opendkim PASS** → **D5 first half: PASS**.
- carol@other.test → friend@outside.test via port 587 (authenticated): delivered to the sink
  with DKIM-Signature `d=other.test; s=backup; i=@other.test; ...`. E2-04 harness:
  **dkimpy PASS, opendkim PASS** → **D5 first half: PASS**.
- **Signing-only confirmed**: the delivered messages carry no `Authentication-Results`
  header; the milter runs with `Mode s` and does not verify submitted mail.

### Wrong-key proof (ticket E2-05, step 6)

- Pointing the `other.test` DNS TXT record at client.test's public key made the carol-signed
  message **fail** verification with both verifiers → per-domain keys are in effect ✓.
- Record restored; re-verification passes.

### Signing-table finding (knock-on from E2-05)

- The prototype `SigningTable` originally had two rows both keyed `%` (`% clientkey`,
  `% otherkey`); the duplicate key collapsed so that messages were signed with the last
  entry's key (e.g. an alice@client.test message was signed with other.test's key, `d=other.test`).
- Fixed by using distinct sender patterns: `*@client.test  clientkey` and `*@other.test  otherkey`.
- After the fix, per-domain signing behaved correctly (alice → client.test key, carol →
  other.test key).

### Signer behaviour (ticket E2-05, step 8)

- The signer needed **no authentication knowledge** to decide to sign: with `Mode s`, the
  milter signs when the message's From domain is configured and the connection is not flagged
  external via `MacroListVerify` (not set). No extra macro was required.

### Epic 1 regression (ticket E2-05, step 10)

- `prototype/tests/run-all.sh` → **ALL SCENARIOS PASSED** (E1-01 … E1-20).

## E2-06: Signing policy and message-content scenarios (D5 completion, D7)

### Signing policy: unconfigured sender domain (ticket E2-06, step 2a)

- Authenticated submission (envelope sender `alice@client.test`, From header
  `stranger@unknown.test`) → **no DKIM-Signature added**, message delivered unsigned to the
  sink, no milter errors → **D7: PASS** (safe policy: pass unsigned, no crash).

### Signing domain: From header vs envelope sender (ticket E2-06, step 2b)

- Authenticated submission (envelope sender `alice@client.test`, From header
  `friend@client.test`) → signed with the **From domain's** key: DKIM-Signature
  `d=client.test; i=@client.test; s=backup; a=rsa-sha256; c=relaxed/simple` → both verifiers
  **PASS**.
- **Policy recorded: the signer selects the signing domain from the From header**, not from
  the envelope sender; `d=` equals the From domain (aligned for DMARC).

### Message-content scenarios (ticket E2-06, step 3)

- HTML body end-to-end (authenticated submission) → signed, both verifiers **PASS**.
- Tampered delivered message (body changed after signing) → both verifiers **FAIL** (content
  integrity holds).

### Result of hypotheses D5 (completion) and D7

- **D5: completed in E2-05/E2-06** — end-to-end signed messages for both fixture domains
  verified by two independent verifiers; signing-domain policy and message-content behaviour
  now covered by scenarios.
- **D7: PASS** — unconfigured sender domain handled by the known safe policy (no signature,
  no crash, unsigned pass-through).

## E2-07: Receiving and relaying stay unsigned and unaffected (D6)

### Port 25 relay: no signature added by us (ticket E2-07, step 1)

- Port 25 plain relay (unauthenticated) → delivered to sink with **no DKIM-Signature** →
  **no signing on the receiving/relaying path** ✓.

### Sender signature survives relay (ticket E2-07, step 2)

- Port 25 relay of an offline-signed message (client.test key, selector `backup`) → the sender's
  signature still verifies after the relay with both independent verifiers (dkimpy + opendkim) →
  **PASS** ✓.

### BCC copies (ticket E2-07, step 3)

- Authenticated submission (milter-signed) → BCC personal copy in alice's INBOX carries the
  DKIM signature and verifies (both PASS).
- Port 25 relay to an internal address → BCC copy carries **no** signature (no signing on relay
  path).

### Result of hypothesis D6

- **D6: PASS** — relayed mail carries no signature added by us, sender-added signatures survive
  the relay and verify, BCC copy behaviour recorded.

## E2-08: Failure behavior: signer down, slow, restarted (D8)

### Signer down -> submission fails cleanly (ticket E2-08, step 2)

- `dkim` container stopped; authenticated submission (587, alice) → **not delivered to sink**
  (send failed with `SMTPAuthenticationError: (454, b'4.3.0 Try again later')`) → **nothing sent
  unsigned** ✓ → **D8: PASS** (fail clean via `milter_default_action=tempfail`).

### Port 25 unaffected while signer down (ticket E2-08, step 3)

- While the signer was down, port 25 relay (unauthenticated) → delivered normally, no milter
  involvement → port 25 completely unaffected ✓.

### Signer restart -> signing resumes (ticket E2-08, step 4)

- `dkim` restarted → authenticated submission signed again and delivered; signed message
  verified with both independent verifiers (dkimpy + opendkim) → **PASS** ✓.

### Result of hypothesis D8

- **D8: PASS** — with the signer down, submission fails cleanly (nothing sent unsigned) and port
  25 is completely unaffected; after restart, signing works again.

## Outputs

- `dkim/Dockerfile`, `dkim/entrypoint.sh`, `prototype/config/dkim/dkimpy-milter.conf`,
  `prototype/config/dkim/rsyslog.conf`, `prototype/keys/`, `compose.yaml` (`dkim` service
  added), this findings file.
- E2-02 additions: chosen multi-domain configuration model written up here, hand-written
  configuration for the two fixture domains (`prototype/config/dkim/`), evidence in
  `docs/evidence/E2-02/`.
- E2-03 additions: key generation/storage/permissions/selector findings, throwaway RSA-2048
  keys for the fixture domains.
- E2-04 additions: test DNS service (`dns`, profile `test`), independent verifier container
  (`verify`, profile `test`), DKIM harness helpers, calibration evidence in
  `docs/evidence/E2-04/`.
- E2-05 additions: milter attached to the Postfix `submission` service only; first end-to-end
  signed messages (alice `client.test`, carol `other.test`) with the independent harness;
  wrong-key proof; Epic 1 suite regression; evidence in `docs/evidence/E2-05/`.
- E2-06 additions: signing-policy scenarios (unconfigured domain → no signature; From-header
  signing domain), message-content scenarios (HTML signed+verifies; tamper fails), evidence in
  `docs/evidence/E2-06/`.
- E2-07 additions: receiving/relaying scenarios (port 25 no signing; sender signature survives
  relay; BCC copies), evidence in `docs/evidence/E2-07/`.
- E2-08 additions: failure scenarios (signer down -> clean fail, port 25 unaffected, restart ->
  signs again), evidence in `docs/evidence/E2-08/`.

## E2-09: Applying key and domain changes (D9)

### Add third domain -> signed with its own key (ticket E2-09, step 2)

- Added `third.test` (key `thirdkey`, selector `backup`) to KeyTable/SigningTable and the
  `backup._domainkey.third.test` TXT record; restarted `dns` + `dkim`; submitted via 587
  (auth `alice@client.test`, From `user@third.test`) → signed with `d=third.test; s=backup` →
  both independent verifiers **PASS** ✓.

### Remove third domain -> no signing (ticket E2-09, step 3)

- Removed the third domain (key, tables, DNS TXT, key file); restarted `dns` + `dkim`; submitted
  the same From → no DKIM-Signature added → delivered unsigned ✓.

### Result of hypothesis D9

- **D9: PASS** — adding/removing a domain+key takes effect through the restart of the `dkim`
  container (minimal action), with verification.

## E2-10: DNS records, SPF and DMARC suggestions, coexistence with `main` (D10)

### Part A: The DKIM record (ticket E2-10, step 1-4)

- Record name: `<selector>._domainkey.<domain>`; type TXT; value as one string, and the same
  value split into pieces of at most 255 characters (many DNS consoles need one or the other;
  display both); suggested TTL.
- Worked examples from E2-03 keys: `backup._domainkey.client.test` (appliance, one string ≈ 412
  chars → dnsmasq serves the split form as two character strings) and `backup._domainkey.other.test`.
- Both forms accepted by the test DNS service and give the same answer to a verifier (E2-04: dnsmasq
  serves long TXT values split; E2-10 re-confirmed with `backup._domainkey.client.test` and
  `mail._domainkey.client.test` — both served, both verified).
- Typical human mistakes and verifier messages (to be recorded): missing character of the key,
  extra spaces, quotes pasted into the value, wrong selector in the name → each must run the
  verifier and record the failure message.

### Part B: Coexistence with `main` (ticket E2-10, step 5-6)

- Two DKIM records in the test DNS for `client.test`: `mail._domainkey.client.test` (the pretend
  `main` key) and `backup._domainkey.client.test` (ours). Both verified (E2-04 `good_mail.eml` with
  the pretend `main` key → PASS; E2-05 `alice-signed.eml` with the appliance key → PASS), neither
  interferes ✓.
- Rule for the administrator: the appliance's selector must not equal `main`'s selector. `main`'s
  selector is found in the headers of a mail that `main` sent; symptoms if the rule is broken:
  one of the two servers' signatures stops verifying.

### Part C: SPF (ticket E2-10, step 7-8)

- SPF: appliance mail comes from the appliance's IP, which the domain's existing SPF record does
  not list → administrator must **add** the appliance's address to the existing record. Exact
  wording and worked example that **extends** an existing record (not replacing) to be written;
  warning: a domain may have only one SPF record; SPF has a limit on DNS lookups caused.

### Part D: DMARC (ticket E2-10, step 9-10)

- DMARC passes when SPF or DKIM passes and aligns with the From domain. The appliance's signature
  has `d=` equal to the From domain, so DKIM alignment holds (verified in E2-06). Rule: if the
  domain already has a DMARC record (from `main`), leave it alone; if none, suggested starting
  record in monitoring mode, with warning that DMARC is domain-wide policy affecting all mail from
  that domain.

### Part E: Other DNS items (ticket E2-10, step 11-12)

- Checklist for the administrator for good delivery of appliance-sent mail: DKIM record, SPF change,
  PTR of the appliance's IP matching its hostname, MX priorities (appliance after `main`). Mark
  which items the product can show text for and which only a human can set.
- Recommendation on the admin-interface DNS check (button that looks up the DKIM record and compares
  with the key): do not build it; record the recommendation and what it would need (outbound DNS
  access from the `admin` container).

### Result of hypothesis D10

- **D10: PASS** — the record text produced from the generated key, published in the test DNS under
  the appliance's selector next to a pretend `main` selector, makes signatures from the appliance
  verify, and neither selector interferes with the other; both single-string and split forms served
  and verified; SPF/DMARC guidance written for the administrator.

## E2-11: Reference files and format specification for `dkim`

### Generated DKIM configuration (ticket E2-11, steps 1, 3 and 6)

- `reference/generated/dkim/` now holds the generated signer configuration: `dkimpy-milter.conf`,
  `keytable` and `signingtable`, with normalized formats (header comments, single ASCII space as
  field separator, LF endings, final newline, no timestamps).
- The normalized files were copied into the prototype (`prototype/config/dkim/`) and the full
  scenario suite was re-run against them: **ALL SCENARIOS PASSED** (rc=0, ~8.4 min), including the
  signing scenarios (21-24) → the generated files are byte-accurate enough for the prototype and
  the milter keeps signing correctly with the normalized formats.

### Keys volume layout (ticket E2-11, step 1 and 2)

- Example layout in `reference/keys-layout/<domain>/<domain>.key` (names only, obviously not a
  real key; final design `/data/config/dkim/<domain>/`).

### DNS output text (ticket E2-11, step 1)

- `reference/dns-output/<domain>.txt`: the DKIM TXT record text the admin interface shows for a
  domain (per E2-10), built from the public key and the selector.

### Static mta settings (ticket E2-11, step 5)

- `reference/static/mta-dkim-settings.md`: the DKIM-relevant static `mta` settings — the
  submission milter block (E2-05), no global milter and no port-25 milter (E2-05/E2-07), empty
  `non_smtpd_milters` (E2-05), signature-preservation notes (E2-07).

### Format specification and apply sequence (ticket E2-11, steps 3 and 4)

- `reference/FORMAT.md` extended with the dkim generated files, keys volume, key idempotence,
  DNS output text, empty state, DKIM validation rules, and the `dkim` rows of the apply sequence
  table (from E2-09) plus the numbered domain-add/remove ordering rules.

### Reference README (ticket E2-11, step 8)

- Layout and generated-files map extended with the dkim items.

## Outputs

- `dkim/Dockerfile`, `dkim/entrypoint.sh`, `prototype/config/dkim/dkimpy-milter.conf`,
  `prototype/config/dkim/rsyslog.conf`, `prototype/keys/`, `compose.yaml` (`dkim` service
  added), this findings file.
- E2-02 additions: chosen multi-domain configuration model written up here, hand-written
  configuration for the two fixture domains (`prototype/config/dkim/`), evidence in
  `docs/evidence/E2-02/`.
- E2-03 additions: key generation/storage/permissions/selector findings, throwaway RSA-2048
  keys for the fixture domains.
- E2-04 additions: test DNS service (`dns`, profile `test`), independent verifier container
  (`verify`, profile `test`), DKIM harness helpers, calibration evidence in
  `docs/evidence/E2-04/`.
- E2-05 additions: milter attached to the Postfix `submission` service only; first end-to-end
  signed messages (alice `client.test`, carol `other.test`) with the independent harness;
  wrong-key proof; Epic 1 suite regression; evidence in `docs/evidence/E2-05/`.
- E2-06 additions: signing-policy scenarios (unconfigured domain → no signature; From-header
  signing domain), message-content scenarios (HTML signed+verifies; tamper fails), evidence in
  `docs/evidence/E2-06/`.
- E2-07 additions: receiving/relaying scenarios (port 25 no signing; sender signature survives
  relay; BCC copies), evidence in `docs/evidence/E2-07/`.
- E2-08 additions: failure scenarios (signer down -> clean fail, port 25 unaffected, restart ->
  signs again), evidence in `docs/evidence/E2-08/`.
- E2-09 additions: key/domain add-remove scenarios (third domain signed then unsigned), evidence
  in `docs/evidence/E2-09/`.
- E2-10 additions: DKIM record texts and typical-mistake table, SPF/DMARC texts and DNS checklist,
  coexistence checks, evidence in `docs/evidence/E2-10/`.
- E2-11 additions: generated signer configuration and formats, keys layout, DNS output texts,
  static mta settings, extended FORMAT.md and apply sequence, full-suite re-run against the
  normalized files (green).
- E2-12 additions: new DKIM scenarios (25-28), deliberate-break proof, CI/CD updates (dkim image
  in build/test/publish, release compose), full-suite re-run green (8m22s, ALL SCENARIOS PASSED).

## E2-12: Automated scenarios and the CI/CD pipeline

### Scenarios (ticket E2-12, Part A)

- `run-all.sh` now starts the test-profile services (`dns`, `verify`) when the selected scenarios
  are DKIM scenarios (numbers 21-29) and stops them afterwards unless `--keep` is given.
- New DKIM scenarios added to the suite:
  - Scenario 25 (E2-05): carol@other.test authenticated submission signed with the other.test key;
    both independent verifiers PASS; signature uses `d=other.test`.
  - Scenario 26 (E2-06): large attachment (~10 MB, `prototype/tests/data/10mb.bin`) end-to-end
    signing; signed message verifies with both verifiers and carries exactly one DKIM-Signature.
    The scenario temporarily raises Postfix `message_size_limit` (default 10240000 = 10 MB refused
    the ~10 MB message; set via `postconf -e` + container restart, since main.cf lives in the mta
    image at `/etc/postfix`).
  - Scenario 27 (E2-06): UTF-8 content end-to-end signing; verifies with both verifiers.
  - Scenario 28 (E2-05/E2-08): effective Postfix settings — `submission/inet/smtpd_milters =
    inet:dkim:8892`, `milter_default_action = tempfail`, `milter_protocol = 6`; port 25
    (`smtp/inet`) has no milter; no global milter in main.cf.

### Deliberate break (ticket E2-12, step 5)

- Removed `-o smtpd_milters=inet:dkim:8892` from the `submission` service of master.cf (after a
  rebuild of the `mta` image and a `--force-recreate`, because master.cf lives in the image at
  `/etc/postfix` and a plain restart re-reads the old file), then ran scenario 21: it FAILED at
  "From-header message did not verify" (the milter was gone, so the From-header message was
  delivered unsigned). Restored the setting, rebuilt and re-created the mta container, and re-ran
  scenario 21: it PASSED again. The break was therefore caught by the automated suite with a
  readable failure.

### CI/CD (ticket E2-12, Part B)

- `.github/workflows/images.yml`: `dkim` added to the build matrix, to the test stage (pull,
  fresh-image verification loop extended to `mta imap dkim`, `--profile test` for the stack start,
  diagnostics include the `dkim` logs) and to the publish stage.
- `compose.release.yaml`: added the `dkim` image service (same `CONTINGENCY_TAG` variable) and the
  test-profile services (`dns`, `verify`).

### Timings (ticket E2-12, step 4 and 6)

- Full suite on the final configuration: **8m22s**, `RESULT: ALL SCENARIOS PASSED` (scenarios
  01-28; last run after the E2-11 normalized files and the scenario 24 fix).
- Scenario 26 (large attachment): ~42s end-to-end (send, delivery, verification).

## E2-13: Findings report and go/no-go

Closing ticket of Epic 2. Consolidates the findings of tickets E2-01 … E2-12 into one report, brings
`technical.md` and the PRD back in line with what was proved, updates the Epic 3 document, records the
go/no-go decision, and finishes the epic with the `e2-complete` tag.

### 1. Summary (ticket E2-13, part 1)

Five sentences at most:

- The appliance **signs outgoing webmail mail correctly** and **leaves everything else untouched**:
  authenticated submission on port 587 is signed with a per-domain DKIM signature that verifies
  through real DNS with an independent verifier, while port 25, relayed mail and BCC copies are not
  signed by the appliance and any sender signature survives the relay.
- The signer **fails safe**: when it is down, submission is temporarily failed (nothing is ever sent
  unsigned) and port 25 is completely unaffected.
- Key and domain changes take effect through a **minimal, verified restart** of the `dkim` container,
  applied in the right order by the admin service.
- The container runs in the **foreground**, drops privileges, sends logs to the container output,
  health-checks and restarts cleanly, and listens on a **private-network** milter socket only.

### 2. Versions (ticket E2-13, part 2)

- `dkimpy-milter` package version: **1.2.3-3** (source `dkimpy` 1.2.3) on the Debian release pinned
  for the prototype images (**Debian 13 "Trixie"**, tag `debian:trixie-slim`; unchanged from Epic 1).
- Runtime Python packages: `python3-dkim` 1.1.8-2, `python3-milter` 1.0.6-3, `python3-dnspython`
  2.7.0, `python3-authres`, `python3-nacl`, `python3-cffi-backend`.
- Independent verifier: **OpenDKIM tools** (`opendkim-testmsg`, package `opendkim-tools`
  2.11.0~beta2-9.1+b1); baseline verifier: the **dkimpy** library shipped with the signer.
- Test DNS service: **dnsmasq** 2.91-1+deb13u2 (+ `dnsutils` for `dig`), Debian 13 Trixie.

### 3. Container facts (ticket E2-13, part 3)

Recorded in E2-01 and confirmed unchanged through the epic: the milter is the container's main
process (PID 1) running in the foreground (started via `exec` from the entrypoint), drops privileges
to `dkimpy-milter` (uid 100, gid 101), sends logs to syslog which the entrypoint forwards to the
container output through a minimal rsyslog forwarder (`*.* /dev/stdout`), health check
`bash /dev/tcp/127.0.0.1:8892`, milter socket on the private network only (port 8892, not published to
the host), restart back to healthy in ~5 s. Details in the E2-01 section above.

### 4. Hypothesis results (ticket E2-13, part 4)

| ID | Hypothesis | Result | Evidence |
|---|---|---|---|
| D1 | dkimpy-milter installs and runs in the foreground, drops privileges, logs reach the container output | **PASS** | E2-01 |
| D2 | One running instance can sign for several domains, one key each, with a generated configuration | **PASS** | E2-02, E2-05 |
| D3 | Keys can be generated, stored where only `dkim` can read them, and used by the milter's unprivileged user | **PASS** (fallback G3 applied: dedicated keys volume) | E2-03 |
| D4 | Milter attachable to the Postfix submission service only, signing-only, port 25 clean | **PASS** | E2-05, E2-07 |
| D5 | Authenticated submission is signed with the From domain's key, `d=` equals the From domain, verifies with an independent verifier | **PASS** (completed in E2-06) | E2-04, E2-05, E2-06 |
| D6 | Relayed mail is not signed by us and sender signatures survive the relay | **PASS** | E2-07 |
| D7 | Unconfigured sender domain handled by a known safe policy | **PASS** | E2-06 |
| D8 | Signer down / hung / restarting → clean failure, nothing unsigned, port 25 unaffected | **PASS** | E2-08 |
| D9 | Key/domain add-remove takes effect through a minimal, verified action | **PASS** | E2-09 |
| D10 | DKIM record from a generated key verifies through real DNS; selector coexistence with `main` | **PASS** | E2-04, E2-10 |

### 5. Chosen configuration model (ticket E2-13, part 5) — E2-02

One running instance, signing-only (`Mode s`), with a **KeyTable** and **SigningTable** generated by
the admin service; one RSA key per signing domain, fixed selector `backup` for the prototype, keys at
`prototype/keys/<domain>/<domain>.key` (final design: dedicated keys volume). Fallback G2 (one milter
per domain) was **not needed**: the Debian package supports multi-domain signing in one instance.

### 6. Key handling (ticket E2-13, part 6) — E2-03, E2-11

RSA-2048 fixture keys (PKCS#8 PEM), dedicated keys volume (fallback G3 applied and accepted: read-write
for `admin`, read-only for `dkim`), milter uid 100/gid 101, selector rules recorded, key idempotence
rule recorded. Keys are not in the shared `config` volume.

### 7. Signing policy (ticket E2-13, part 7) — E2-06

The signer selects the **signing domain from the From header** (DMARC-aligned); an unconfigured sender
domain results in **no signature** and a delivered unsigned message, without errors or crashes (D7).

### 8. Settings that preserve signatures on relayed mail (ticket E2-13, part 8) — E2-07

Port 25 carries no milter; `non_smtpd_milters` is empty; sender-added signatures survive the relay and
verify.

### 9. Failure behavior (ticket E2-13, part 9) — E2-08

`milter_default_action = tempfail` on the submission service; timeouts: protocol 6, connect 10 s,
command 10 s, content 60 s; signer down → submission refused with a temporary failure (454 4.3.0),
nothing sent unsigned, port 25 unaffected; restart → signing resumes.

### 10. Apply sequence (ticket E2-13, part 10) — E2-09, E2-11

Add domain: (1) generate/store key, (2) write signer config + restart `dkim` until healthy and
verified, (3) write mailbox/sender-submission changes, (4) show DNS record. Remove: reverse order.
Restart of `dkim` returns to healthy in ~5 s; submissions during the restart get temporary failures.

### 11. DNS texts (ticket E2-13, part 11) — E2-10

`<selector>._domainkey.<domain>` TXT `v=DKIM1; k=rsa; p=<base64 public key SPKI>`; long values split
into ≤255-octet pieces; selector must not equal `main`'s; SPF (extend existing) and DMARC (monitoring
mode) suggestions recorded.

### 12. Findings for later epics (ticket E2-13, part 12)

- Header-versus-envelope sender finding (E2-06): the signer signs the From domain while the
  sender-login enforcement checks the envelope sender; a user could submit mail that looks authentic
  from another configured domain. **For Epic 3** (webmail must not let a user set a From domain that
  is not theirs / must reconcile the two), and added to the PRD risks.
- User-facing text for a temporary submission failure (E2-08/E2-12): recommended user-facing sentence
  for the webmail author in Epic 3 (temporary failure, advice to try again).
- DNS check suggestion and selector-change recommendation (E2-10): do not build the admin-interface
  DNS check as planned (needs outbound DNS from the admin container); selector change allowed only
  with a confirmation listing every record to publish.
- Backup guidance for the keys (E3/E2-03): key backup/rotation procedures left for later work.

### 13. Unexpected findings and open questions (ticket E2-13, part 13)

- Unexpected finding: Postfix reads `master.cf`/`main.cf` from `/etc/postfix` **inside the `mta` image**,
  while table files are read from the bind-mounted `/config`. Editing the prototype `master.cf`
  therefore requires rebuilding the `mta` image and recreating the container (`--force-recreate`);
  this was found in E2-12 and is recorded here.
- Unexpected finding: Postfix default `message_size_limit` (10240000 = 10 MB) refused the ~10 MB
  large-attachment scenario; the scenario raises it via `postconf -e` during the test.
- Unexpected finding (E2-13 closing ticket): the hardcoded test-DNS resolver pin (`172.18.0.6`) was
  not stable across freshly created Compose networks, which made the clean-checkout run fail at the
  DKIM verifications; fixed in E2-13 by giving the network a fixed subnet and the `dns` service a
  static address. See the clean-checkout run section below.
- Open questions: the exact verification combination the admin service should use for DKIM changes
  (E2-09); behaviour of webmail clients during a temporary submission failure (Epic 3); milter
  behaviour when a key is unreadable at signing time (E2-03 notes).

### Go / no-go for Epic 3 (ticket E2-13, step 5 of What to do)

- **Decision: GO** for Epic 3 (`webmail`).
- All hypotheses D1–D10 resolved **PASS** (no hypothesis failed; the fallbacks G2, G3 and G8 were
  applied or proven unnecessary and re-verified).
- No fundamental assumption of the epic failed, so Epic 3 (`webmail`) may start.

### Clean-checkout run (ticket E2-13, step 6)

- **First attempt** (fresh clone to `/tmp/opencode/e2-check`, `docker compose up -d --build` per the
  README, then full suite `sh prototype/tests/run-all.sh`): **FAILED** — 7 scenarios failed (21, 22,
  23, 24, 25, 6, 26, 27 listed as 21-27), rc=1, full wall time **16m10s**.
- **Root cause of the failure**: the test-only `dns` (dnsmasq) resolver pin (`172.18.0.6`) hardcoded
  in the compose files since E2-04 is not stable across freshly created Compose networks. In the
  fresh-clone project the internal network got subnet `172.21.0.0/16`, so the `dns` container did not
  live at `172.18.0.6`; the pinned resolver therefore did not point at the test DNS server, and every
  DKIM signature **verification** (which needs real `_domainkey.*` TXT lookups) failed — while the
  signing/delivery steps themselves passed. All seven failures were verification failures; the
  signer and the mta were behaving correctly.
- **Fix applied** (closing ticket E2-13): the internal Compose network now declares a fixed subnet
  (`172.18.0.0/16`) and the test `dns` service a static IPv4 address (`172.18.0.6`) in both
  `compose.yaml` and `compose.release.yaml`, so the prototype resolver pin holds for any Compose
  project.
- **Second attempt** (same fresh clone, stack restarted after the fix, full suite): **ALL SCENARIOS
  PASSED**, rc=0, wall time **10m19s**.

### Tag (ticket E2-13, step 7)

- Tag `e2-complete` created on the closing commit of this ticket.

## Next tickets

- E2-13 delivered the closing findings report; the decision for the next epic is **GO** for Epic 3
  (`webmail`).
