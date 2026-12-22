| Break | Container | Check at once | To unhealthy (s) | Check after repair | To healthy (s) |
|---|---|---|---|---|---|
| mta-frozen | mta | unhealthy: no SMTP greeting within 5 seconds | 67 | ok | 28 |
| webmail-frozen | webmail | unhealthy: no login form | 84 | ok | 27 |
| webmail-db-unreadable | webmail | unhealthy: no login form | 85 | ok | 27 |
| imap-auth-frozen | imap | unhealthy: the user lookup failed (exit 137) | 96 | ok | 28 |
