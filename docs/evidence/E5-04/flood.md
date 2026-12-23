# Connection floods (127.0.0.1:2525), 2026-12-23 14:07 UTC

Limits: smtpd_client_connection_rate_limit = 60 per second,
smtpd_client_connection_count_limit = 50 per client.

```
first 220: 220 backup.client.test ESMTP
first 421: 421 4.7.0 backup.client.test Error: too many connections from 172.20.0.1
burst 300 connections in 1.6 s: 220 x126, 421 x174
```
- PASS a burst of 300 connections as fast as possible: expected limited, got limited
- PASS a normal message 2 seconds later: expected accepted, got accepted

```
first 220: 220 backup.client.test ESMTP
first 421: 421 4.7.0 backup.client.test Error: too many connections from 172.20.0.1
hold 55 connections in 9.0 s: 220 x50, 421 x5
one more while 50 are held: 421 4.7.0 backup.client.test Error: too many connections from 172.20.0.1
released
```
- PASS 55 connections held open (6 per second): expected 50 held, the rest refused, got 50 held, the rest refused
- PASS one more connection while 50 are held: expected refused, got refused
- PASS a normal message after the connections are released: expected accepted, got accepted

Unexpected results: 0
