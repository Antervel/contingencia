# Certificate renewal, invalid replacements and expiry (2026-12-23 14:08 UTC)

Test certificates from a throwaway authority; the stack's TLS folder is
`prototype/tests/output/e5-04/tls` (mode 0700 inside the client).

## Install a, then start the stack on it

```
WARNING CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/a.pem expires within 14 days (Dec 24 14:08:51 2026 GMT)
reload-hook: installed ./prototype/tests/output/e5-04/tls/mail.pem (SHA-256 95:C7:57:D7:A8:A8:04:5C:15:9B:B3:8D:B9:F9:BD:0F:51:DB:D6:A7:8E:7E:C1:76:BF:B4:8E:48:7D:BA:E0:04, valid until Dec 24 14:08:51 2026 GMT)
reload-hook: the mta is not running: the certificate is used at its next start
```
### Renewal under continuous traffic

- PASS port 25 serves certificate a before: expected 95:C7:57:D7:A8:A8:04:5C:15:9B:B3:8D:B9:F9:BD:0F:51:DB:D6:A7:8E:7E:C1:76:BF:B4:8E:48:7D:BA:E0:04, got 95:C7:57:D7:A8:A8:04:5C:15:9B:B3:8D:B9:F9:BD:0F:51:DB:D6:A7:8E:7E:C1:76:BF:B4:8E:48:7D:BA:E0:04
```
$ install/tls/reload-hook.sh --env ... b.pem b.key   (14:09:09)
WARNING CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/b.pem expires within 14 days (Dec 25 14:08:51 2026 GMT)
reload-hook: installed ./prototype/tests/output/e5-04/tls/mail.pem (SHA-256 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27, valid until Dec 25 14:08:51 2026 GMT)
reload-hook: mail server reloaded (sessions in progress continue)
reload-hook: port 25 (127.0.0.1:2525) serves the new certificate
(exit 0)
```
- PASS the hook installs b: expected 0, got 0

Traffic: 30 messages over TLS from 14:09:05.289175938 to 14:09:17.865831458 (UTC), one every ~0.5 s.
- PASS messages refused or failed during the replacement: expected 0, got 0
- PASS the TLS session open across the reload completes: expected queued, got queued
- PASS port 25 serves certificate b after: expected 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27, got 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27
- PASS messages delivered to main (traffic + the long session): expected 31, got 31

### Invalid replacements (the hook must refuse; b stays served)

```
$ install/tls/reload-hook.sh --env ... b.pem a.key
WARNING CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/b.pem expires within 14 days (Dec 25 14:08:51 2026 GMT)
ERROR   CONTINGENCY_TLS_KEY: /src/prototype/tests/output/e5-04/certs/a.key does not belong to /src/prototype/tests/output/e5-04/certs/b.pem (CONTINGENCY_TLS_CERT); use the key the certificate was issued for
reload-hook: refused: 1 error(s); the installed certificate is unchanged
(exit 1)
```
- PASS the hook refuses: wrong key: expected 1, got 1
- PASS port 25 still serves b after: wrong key: expected 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27, got 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27
```
$ install/tls/reload-hook.sh --env ... expired.pem expired.key
ERROR   CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/expired.pem has expired (Dec 23 13:08:51 2026 GMT); install a renewed certificate
reload-hook: refused: 1 error(s); the installed certificate is unchanged
(exit 1)
```
- PASS the hook refuses: expired: expected 1, got 1
- PASS port 25 still serves b after: expired: expected 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27, got 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27
```
$ install/tls/reload-hook.sh --env ... othername.pem othername.key
WARNING CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/othername.pem expires within 14 days (Dec 24 14:08:51 2026 GMT)
ERROR   CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/othername.pem does not name backup.client.test (CONTINGENCY_PUBLIC_HOSTNAME); use a certificate issued for that name
reload-hook: refused: 1 error(s); the installed certificate is unchanged
(exit 1)
```
- PASS the hook refuses: wrong name: expected 1, got 1
- PASS port 25 still serves b after: wrong name: expected 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27, got 58:88:0C:EB:9D:88:DF:D5:87:4B:EE:AF:44:FA:12:59:AD:11:17:84:7C:C6:DC:08:CC:00:68:DB:E6:53:7F:27

## Expiry

```
WARNING CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/short.pem expires within 14 days (Dec 23 14:12:51 2026 GMT)
reload-hook: installed ./prototype/tests/output/e5-04/tls/mail.pem (SHA-256 64:BC:4A:2B:9F:9B:B2:32:74:27:FB:27:EE:24:0B:9C:80:7E:CB:5F:84:2E:B7:37:56:7A:11:CF:FC:E7:CE:E7, valid until Dec 23 14:12:51 2026 GMT)
reload-hook: mail server reloaded (sessions in progress continue)
reload-hook: port 25 (127.0.0.1:2525) serves the new certificate
```

### Expiry: before

- PASS port 25 serves the short-lived certificate: expected 64:BC:4A:2B:9F:9B:B2:32:74:27:FB:27:EE:24:0B:9C:80:7E:CB:5F:84:2E:B7:37:56:7A:11:CF:FC:E7:CE:E7, got 64:BC:4A:2B:9F:9B:B2:32:74:27:FB:27:EE:24:0B:9C:80:7E:CB:5F:84:2E:B7:37:56:7A:11:CF:FC:E7:CE:E7
```
WARNING: installed certificate: expires on Dec 23 14:12:51 2026 GMT, within 21 days; check that the renewal runs
WARNING: served on port 25: expires on Dec 23 14:12:51 2026 GMT, within 21 days; check that the renewal runs
(exit 1)
```
- PASS the expiry check warns before expiry: expected 1, got 1

(waited until the short-lived certificate expired)

### Expiry: after

```
CRITICAL: installed certificate: EXPIRED on Dec 23 14:12:51 2026 GMT; renew it now (senders that verify refuse it; docs/RUNBOOKS.md)
CRITICAL: served on port 25: EXPIRED on Dec 23 14:12:51 2026 GMT; renew it now (senders that verify refuse it; docs/RUNBOOKS.md)
(exit 2)
```
- PASS the expiry check is critical after expiry: expected 2, got 2
- PASS an opportunistic sender (no verification) still delivers: expected accepted, got accepted
- PASS a sender that verifies refuses it: expected certificate has expired, got certificate has expired
```
$ install/tls/reload-hook.sh --env ... short.pem short.key   (the expired one again)
ERROR   CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/short.pem has expired (Dec 23 14:12:51 2026 GMT); install a renewed certificate
reload-hook: refused: 1 error(s); the installed certificate is unchanged
(exit 1)
```
- PASS the hook refuses the expired certificate: expected 1, got 1

## Restore

```
WARNING CONTINGENCY_TLS_CERT: /src/prototype/tests/output/e5-04/certs/a.pem expires within 14 days (Dec 24 14:08:51 2026 GMT)
reload-hook: installed ./prototype/tests/output/e5-04/tls/mail.pem (SHA-256 95:C7:57:D7:A8:A8:04:5C:15:9B:B3:8D:B9:F9:BD:0F:51:DB:D6:A7:8E:7E:C1:76:BF:B4:8E:48:7D:BA:E0:04, valid until Dec 24 14:08:51 2026 GMT)
reload-hook: mail server reloaded (sessions in progress continue)
reload-hook: port 25 (127.0.0.1:2525) serves the new certificate
```

Unexpected results: 0
