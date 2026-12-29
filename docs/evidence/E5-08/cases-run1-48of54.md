# E5-08 installer kit cases (2026-12-29T18:05:05Z, test host contingency-e506-host:28.3.3-bundled)

| Case | Wanted | Exit | Result | Time | Line |
|---|---|---|---|---|---|
| pf-clean | 0 | 0 | PASS | 17s | READY (read the warnings above) |
| pf-clock-unknown | 0 | 0 | PASS | 17s | UNKNOWN clock: neither timedatectl nor chronyc is installed: synchronization not checked |
| pf-clock-off | 1 | 0 | FAIL | 18s | (no line matched: ^FAIL +clock: not synchronized) |
| pf-clock-ok | 0 | 0 | FAIL | 18s | (no line matched: ^PASS +clock: synchronized) |
| pf-os-supported | 0 | 0 | FAIL | 17s | (no line matched: ^PASS +operating system: ubuntu 24.04) |
| pf-os-other | 0 | 0 | PASS | 17s | WARN operating system: alpine 3.22.1 is not a supported system |
| pf-no-docker | 1 | 0 | FAIL | 18s | (no line matched: ^FAIL +container runtime: the docker command is not installed) |
| pf-port-in-use | 1 | 1 | PASS | 17s | FAIL settings: CONTINGENCY_SMTP_BIND: port 25 is already in use on this host; free it or choose another port |
| install-port-in-use | 1 | 1 | PASS | 17s | FAILED: the readiness check found a FAIL (above); nothing was installed in this run |
| install-port-in-use-nothing | 0 | 0 | PASS | 1s | volumes: 0 |
| pf-wrong-gid | 1 | 1 | PASS | 17s | FAIL socket: /var/run/docker.sock belongs to group 2375, the settings say DOCKER_GID=12345 |
| install-wrong-gid | 1 | 1 | PASS | 18s | FAILED: the readiness check found a FAIL (above); nothing was installed in this run |
| pf-expired-cert | 1 | 1 | PASS | 18s | FAIL settings: CONTINGENCY_TLS_CERT: /etc/contingency/cert-variants/expired-fullchain.pem has expired (Feb 1 00:00:00 2025 GMT); install a renewed certificate |
| install-expired-cert | 1 | 1 | PASS | 17s | FAILED: the readiness check found a FAIL (above); nothing was installed in this run |
| pf-no-chain | 1 | 1 | PASS | 17s | FAIL certificate: the file holds the certificate only, without its chain |
| pf-wrong-name | 1 | 1 | PASS | 17s | FAIL settings: CONTINGENCY_TLS_CERT: /etc/contingency/cert-variants/other-fullchain.pem does not name backup.client.test (CONTINGENCY_PUBLIC_HOSTNAME); use a ce |
| pf-wrong-key | 1 | 1 | PASS | 18s | FAIL settings: CONTINGENCY_TLS_KEY: /etc/contingency/cert-variants/other.key does not belong to /etc/contingency/cert/fullchain.pem (CONTINGENCY_TLS_CERT); use  |
| pf-bind-not-here | 1 | 1 | PASS | 17s | FAIL CONTINGENCY_SMTP_BIND: 192.0.2.99 is not an address of this host |
| pf-unpinned-tag | 1 | 1 | PASS | 17s | FAIL settings: CONTINGENCY_TAG: "latest" is not pinned; give a release version (for example 1.0.0) or a full commit hash |
| pf-secret-in-file | 1 | 1 | PASS | 17s | FAIL settings: ADMIN_PASSWORD: a secret must not be in this file; put it in a file under CONTINGENCY_SECRETS_DIR |
| pf-main-unreachable | 0 | 0 | PASS | 27s | WARN main: 192.0.2.1:25 does not answer from this host within 10 s |
| pf-outbound-blocked | 0 | 0 | PASS | 17s | WARN outgoing port 25: 192.0.2.1 does not answer within 10 s |
| pf-dns | 0 | 0 | PASS | 17s | WARN DNS: backup.client.test does not resolve |
| pf-bundle-bad | 1 | 1 | PASS | 17s | FAIL bundle: a file in /tmp/bad does not match its checksum |
| pf-registry-missing | 1 | 1 | PASS | 66s | UNKNOWN image: the registry did not answer for ghcr.io/antervel/contingencia/admin:9.9.9-nonexistent |
| pf-registry-offline | 0 | 0 | PASS | 3s | WARN image: ghcr.io/antervel/contingencia/admin:0.0.0-local is not present, and the registry was not checked (--no-outside) |
| install-dry-run | 0 | 0 | PASS | 27s |  created: would run: docker volume create --label com.docker.compose.project=contingency --label com.docker.compose.volume=config contingency_config |
| install-dry-run-nothing | 0 | 0 | PASS | 1s | volumes: 0 containers: 0 |
| install-clean | 0 | 0 | PASS | 207s |  INITIAL ADMINISTRATOR PASSWORD (shown once, never stored in clear): |
| install-password-file-gone | 0 | 0 | PASS | 0s | gone |
| install-password-works | 0 | 0 | PASS | 1s | 303 |
| install-rerun | 0 | 0 | PASS | 24s |  the administrator already exists: nothing to do (a lost password: operator guide section 11) |
| install-rerun-unchanged | 0 | 0 | PASS | 1s | unchanged |
| install-rerun-no-password | | | PASS | | no line matches: INITIAL ADMINISTRATOR PASSWORD |
| pf-installed | 0 | 0 | PASS | 18s | INFO an installation of "contingency" exists (volumes: contingency_config contingency_dkim-keys contingency_mail contingency_queue contingency_webmail-db ; cont |
| pf-other-project | 1 | 1 | PASS | 18s | FAIL an appliance with the project name "contingency" exists on this host |
| verify-clean | 0 | 0 | PASS | 13s | THE INSTALLATION WORKS |
| verify-domain | 0 | 0 | PASS | 18s | PASS signing key: client.test, matches the record the admin interface shows |
| verify-report | 0 | 0 | PASS | 1s |  release: 0.0.0-local, project contingency |
| verify-smoke | 0 | 0 | PASS | 20s | PASS smoke: the message is in the mailbox of alice@client.test |
| verify-stopped | 1 | 1 | PASS | 16s | FAIL dkim: exited unhealthy |
| verify-missing-key | 1 | 1 | PASS | 17s | FAIL signing key: client.test has no key |
| verify-wrong-cert | 1 | 1 | PASS | 21s | FAIL certificate: OK: installed certificate: valid until Dec 29 18:05:44 2027 GMT; CRITICAL: installed certificate: does not name backup.client.test; OK: served |
| verify-extra-port | 1 | 1 | PASS | 18s | FAIL audit: imap: publishes 143/tcp=127.0.0.1:1143 (it must publish none) |
| verify-unhealthy | 1 | 1 | PASS | 55s | FAIL admin: running unhealthy |
| verify-restored | 0 | 1 | FAIL | 18s | (no line matched: THE INSTALLATION WORKS) |
| install-killed-1-state | 0 | 0 | PASS | 1s | secret kept for the next run |
| install-continued | 0 | 0 | FAIL | 34s | (no line matched: a password generated by an earlier, interrupted run) |
| install-killed-1-at-images | | | PASS | | === Step 5 of 7: images |
| install-killed-2-at-start | | | PASS | |  waiting for every service to be healthy (up to 300s) |
| install-killed-2-no-password | | | PASS | | no line matches: INITIAL ADMINISTRATOR PASSWORD |
| install-continued-password-works | 0 | 0 | PASS | 1s | 303 |
| install-main-unreachable | | | PASS | | WARN main: 192.0.2.1:25 does not answer from this host within 10 s |
| verify-after-interruptions | 0 | 0 | PASS | 14s | THE INSTALLATION WORKS |

48 PASS, 6 FAIL
