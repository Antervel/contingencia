| Break | Container | Check at once | To unhealthy (s) | Check after repair | To healthy (s) |
|---|---|---|---|---|---|
| admin-invalid-state | admin | unhealthy: HTTP/1.1 503 Service Unavailable | 30 | ok | 13 |
| admin-missing-file | admin | unhealthy: HTTP/1.1 503 Service Unavailable | 41 | ok | 11 |
| admin-frozen | admin | unhealthy: the admin service does not answer: Resource temporarily unavailable (os error 11) | 53 | ok | 12 |
| imap-missing-users | imap | unhealthy: the user file is missing or unreadable | 73 | ok | 27 |
| imap-auth-frozen | imap | ok | timeout(healthy) | ok | 1 |
| imap-master-frozen | imap | unhealthy: no IMAP greeting within 5 seconds | 86 | ok | 25 |
| dkim-missing-key | dkim | unhealthy: the key /keys/client.test/client.test.key is missing or unreadable | 69 | ok | 26 |
| dkim-frozen | dkim | unhealthy: the milter does not answer: timed out | 95 | ok | 27 |
| mta-missing-table | mta | unhealthy: the table relay_recipients is missing or unreadable | 75 | ok | 26 |
| mta-malformed-table | mta | unhealthy: the table transport has errors: postmap: warning: /config/generated/postfix/transport, line 9: expected format: key whitespace value -- ignoring this line | 86 | ok | 25 |
| mta-frozen | mta | ok | timeout(healthy) | ok | 1 |
| webmail-frozen | webmail | ok | timeout(healthy) | ok | 1 |
| webmail-db-unreadable | webmail | ok | timeout(healthy) | ok | 0 |
