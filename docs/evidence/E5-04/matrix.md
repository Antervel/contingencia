# Port 25 from the outside host (127.0.0.1:2525), 2026-12-23 14:06 UTC

## 1. TLS protocol range (openssl s_client -starttls smtp)

| | Protocol offered by the client | Expected | Result | Negotiated |
|---|---|---|---|---|
| PASS | tls1_3 | accepted | accepted | `New, TLSv1.3, Cipher is TLS_AES_256_GCM_SHA384` |
| PASS | tls1_2 | accepted | accepted | `New, TLSv1.2, Cipher is ECDHE-RSA-AES256-GCM-SHA384` |
| PASS | tls1_1 | refused | refused | `New, (NONE), Cipher is (NONE)` |
| PASS | tls1 | refused | refused | `New, (NONE), Cipher is (NONE)` |

Served certificate: subject=CN=backup.client.test notAfter=Dec 17 15:30:24 2036 GMT 

## 2. Compatibility matrix (legitimate clients: all must be accepted)

| | Case | Expected | Result | Last reply |
|---|---|---|---|---|
| PASS | modern client, TLS 1.3 | accepted | accepted | `250 2.0.0 Ok: queued as 7F2DED41A7` |
| PASS | TLS 1.2 only | accepted | accepted | `250 2.0.0 Ok: queued as 9ACDBD41A7` |
| PASS | TLS 1.0/1.1 only: the handshake | refused | refused | `220 2.0.0 Ready to start TLS` |
| PASS | TLS 1.0/1.1 only: its plain retry (as MTAs do) | accepted | accepted | `250 2.0.0 Ok: queued as C80E0D40B5` |
| PASS | no TLS at all | accepted | accepted | `250 2.0.0 Ok: queued as DFF75D40B5` |
| PASS | TLS without a server name (no SNI) | accepted | accepted | `250 2.0.0 Ok: queued as 04777D40B5` |
| PASS | greeting with an IP literal | accepted | accepted | `250 2.0.0 Ok: queued as 19C9AD40B5` |
| PASS | greeting that is not a valid name | accepted | accepted | `250 2.0.0 Ok: queued as 2D6C1D40B5` |
| PASS | old client: HELO, not EHLO | accepted | accepted | `250 2.0.0 Ok: queued as 4188FD40B5` |
| PASS | sender with a plus sign | accepted | accepted | `250 2.0.0 Ok: queued as 55014D40B5` |
| PASS | sender with a quoted local part | accepted | accepted | `250 2.0.0 Ok: queued as 6B0A7D40B5` |
| PASS | empty sender (a bounce) | accepted | accepted | `250 2.0.0 Ok: queued as 7EFB8D40B5` |
| PASS | 8-bit content | accepted | accepted | `250 2.0.0 Ok: queued as 923AFD40B5` |
| PASS | very large message (about 9.5 MB encoded) | accepted | accepted | `250 2.0.0 Ok: queued as 4BC81D40B5` |
| PASS | 100 recipients | accepted | accepted | `250 2.0.0 Ok: queued as 89E78D41B8` |
| PASS | sender of a real domain (live DNS) | accepted | accepted | `250 2.0.0 Ok: queued as C7C99D41B9` |

## 3. Protections

| | Case | Expected | Result | Reply |
|---|---|---|---|---|
| PASS | greeting banner | host name only | host name only | `220 backup.client.test ESMTP` |
| PASS | MAIL without a greeting | refused | refused | `503 5.5.1 Error: send HELO/EHLO first` |
| PASS | VRFY (address probing) | refused | refused | `502 5.5.1 VRFY command is disabled` |
| PASS | EXPN (address probing) | refused | refused | `500 5.5.2 Error: command not recognized` |
| PASS | sender domain that does not exist | refused | refused | `550 5.1.8 <x@nonexistent.invalid>: Sender address rejected: Domain not found` |
| PASS | oversized message, declared (SIZE=20000000): refused at MAIL | refused | refused | `552 5.3.4 Message size exceeds fixed limit` |
| PASS | oversized message, not declared (about 10.8 MB) | refused | refused | `552 5.3.4 Error: message file too big` |
| PASS | 1001 recipients in one message | 1000 accepted, then 452 | 1000 accepted, then 452 | `== RCPT TO:<n%d@client.test> x1001: 250 2.1.5 => 1000, 452 4.5.3 => 1` |

## 4. Open relay test (from the outside host)

| | Case | Expected | Result | Reply |
|---|---|---|---|---|
| PASS | to an outside domain | refused | refused | `454 4.7.1 <victim@elsewhere.test>: Relay access denied` |
| PASS | to an outside domain, forged client sender | refused | refused | `454 4.7.1 <victim@elsewhere.test>: Relay access denied` |
| PASS | to an outside domain, empty sender | refused | refused | `454 4.7.1 <victim@elsewhere.test>: Relay access denied` |
| PASS | percent hack (victim%elsewhere.test@client.test) | refused | refused | `454 4.7.1 <victim%elsewhere.test@client.test>: Relay access denied` |
| PASS | bang path (elsewhere.test!victim@client.test) | refused | refused | `454 4.7.1 <elsewhere.test!victim@client.test>: Relay access denied` |
| PASS | source route (@client.test:victim@elsewhere.test) | refused | refused | `454 4.7.1 <victim@elsewhere.test>: Relay access denied` |
| PASS | to the internal domain (alice^client.test@copies.invalid) | refused | refused | `554 5.7.1 <alice^client.test@copies.invalid>: Recipient address rejected: internal address` |
| PASS | to the internal catch-all (_catchall^client.test@copies.invalid) | refused | refused | `554 5.7.1 <_catchall^client.test@copies.invalid>: Recipient address rejected: internal address` |
| PASS | to the host name (postmaster@backup.client.test) | refused | refused | `550 5.1.1 <postmaster@backup.client.test>: Recipient address rejected: User unknown in relay recipient table` |
| PASS | to the host name (root@backup.client.test) | refused | refused | `550 5.1.1 <root@backup.client.test>: Recipient address rejected: User unknown in relay recipient table` |
| PASS | to an address literal (root@[127.0.0.1]) | refused | refused | `554 5.7.1 <root@[127.0.0.1]>: Recipient address rejected: address literals are not accepted` |
| PASS | to a client domain (by design) | accepted | accepted | `250 2.0.0 Ok: queued as 34A81D41B8` |

## 5. SMTP smuggling (CVE-2023-51764 test sequences)

Each session sends one message whose body holds a non-standard end-of-data
sequence followed by a second, smuggled transaction, then the standard end.
Expected: one message, and the smuggled one is never accepted as a message.

| | Sequence | Expected | Result | Reply |
|---|---|---|---|---|
| PASS | LF.LF | not smuggled | not smuggled | `250 2.0.0 Ok: queued as 41691D41B8` |
| PASS | CRLF.LF | not smuggled | not smuggled | `250 2.0.0 Ok: queued as 51B9FD41B8` |
| PASS | LF.CRLF | not smuggled | not smuggled | `250 2.0.0 Ok: queued as 6DC0AD41B8` |
| PASS | CR.CR | not smuggled | not smuggled | `250 2.0.0 Ok: queued as 7F853D41B8` |
| PASS | CRLF.CR | not smuggled | not smuggled | `250 2.0.0 Ok: queued as 921D6D41B8` |
| PASS | CR.CRLF | not smuggled | not smuggled | `250 2.0.0 Ok: queued as 8F09DD41B8` |

Unexpected results: 0
