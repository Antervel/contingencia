# E5-02 step 3: health check breaks (prototype/tests/e5-02/health-breaks.sh), release stack + test overlay, laptop.
# Health intervals: admin 15s, others 30s; retries 3; timeouts 6s/10s.

| Break | Container | Check at once | To unhealthy (s) | Check after repair | To healthy (s) |
|---|---|---|---|---|---|
| admin-invalid-state | admin | unhealthy: HTTP/1.1 503 Service Unavailable | 42 | ok | 15 |
| admin-missing-file | admin | unhealthy: HTTP/1.1 503 Service Unavailable | 47 | ok | 13 |
| admin-frozen | admin | unhealthy: the admin service does not answer: Resource temporarily unavailable (os error 11) | 59 | ok | 13 |
| imap-auth-frozen | imap | unhealthy: the user lookup failed (exit 137) | 95 | ok | 25 |
| imap-missing-users | imap | unhealthy: the user file is missing or unreadable | 87 | ok | 28 |
| imap-master-frozen | imap | unhealthy: no IMAP greeting within 5 seconds | 96 | ok | 26 |
| dkim-frozen | dkim | unhealthy: the milter does not answer: timed out | 87 | ok | 31 |
| mta-missing-table | mta | unhealthy: the table relay_recipients is missing or unreadable | 83 | ok | 31 |
| mta-frozen | mta | unhealthy: no SMTP greeting within 5 seconds | 84 | ok | 30 |
| webmail-frozen | webmail | unhealthy: no login form | 97 | ok | 30 |
| webmail-db-unreadable | webmail | unhealthy: no login form | 97 | ok | 29 |
| dkim-missing-key | dkim | unhealthy: the key /keys/client.test/client.test.key is missing or unreadable | 67 | ok | 31 |
| mta-malformed-table | mta | unhealthy: the table transport has errors: postmap: warning: /config/generated/postfix/transport, line 9: expected format: key whitespace value -- ignoring this line | 99 | ok | 30 |

First run, kept for the record: dkim-missing-key stayed healthy because the break script moved *.private files (the keys are *.key; script fixed, check unchanged). mta-unreadable-table (chmod 000) stayed healthy and that is correct: Postfix reads its tables as root before dropping privileges, mail kept flowing. It showed the check's postmap exit-status test could not see table errors (exit 1 means both not found and fatal): the check now reads the error output, and the break was replaced with a malformed table line.

imap rows rerun after the imap check fix (a stuck user lookup is now killed: timeout -k 1 5). In the first run the script's own call to the check hung on the stuck lookup, so its times for imap were not the Docker transitions.
