# TLS on the relay to main (2026-12-23 14:17 UTC)

## may, main offers TLS (authority unknown)

```
postfix/relay/smtp[183]: Untrusted TLS connection established to main[172.20.0.5]:1025: TLSv1.3 with cipher TLS_AES_128_GCM_SHA256 (128/128 bits) key-exchange x25519 server-signature RSA-PSS (2048 bits) server-digest SHA256
postfix/relay/smtp[183]: 07189D4127: to=<alice@client.test>, relay=main[172.20.0.5]:1025, delay=0.09, delays=0.01/0.02/0.05/0.01, dsn=2.0.0, status=sent (250 2.0.0 Ok: queued as HkgrAfoMmwooSWUawNxhKE)
```
- PASS may, main offers TLS (authority unknown): expected delivered, got delivered
## verify, main's private authority in main-ca.pem

```
postfix/relay/smtp[184]: Verified TLS connection established to main[172.20.0.9]:1025: TLSv1.3 with cipher TLS_AES_128_GCM_SHA256 (128/128 bits) key-exchange x25519 server-signature RSA-PSS (2048 bits) server-digest SHA256
postfix/relay/smtp[184]: 04703D4127: to=<alice@client.test>, relay=main[172.20.0.9]:1025, delay=0.09, delays=0.01/0.02/0.05/0.01, dsn=2.0.0, status=sent (250 2.0.0 Ok: queued as 4DQckSB7ozTosJYLZqC8aw)
```
- PASS verify, main's private authority in main-ca.pem: expected delivered, got delivered
## encrypt, main does not offer TLS

```
postfix/relay/smtp[184]: 23324D40E5: to=<alice@client.test>, relay=main[172.20.0.5]:1025, delay=0.04, delays=0.01/0.02/0/0, dsn=4.7.4, status=deferred (TLS is required, but was not offered by host main[172.20.0.5])
```
- PASS encrypt, main does not offer TLS: expected not delivered, got not delivered
- PASS the message waits in the queue (encrypt, no TLS at main): expected 1, got 1

## verify, main's certificate has expired

```
postfix/relay/smtp[184]: Untrusted TLS connection established to main[172.20.0.5]:1025: TLSv1.3 with cipher TLS_AES_128_GCM_SHA256 (128/128 bits) key-exchange x25519 server-signature RSA-PSS (2048 bits) server-digest SHA256
postfix/relay/smtp[184]: EBF3CD4127: to=<alice@client.test>, relay=main[172.20.0.5]:1025, delay=0.04, delays=0.01/0.02/0.01/0, dsn=4.7.5, status=deferred (Server certificate not verified)
```
- PASS verify, main's certificate has expired: expected not delivered, got not delivered
```
EBF3CD4127      433 Wed Dec 23 14:19:35  sender@sender.test
                                             (Server certificate not verified)
                                         alice@client.test
```
- PASS the message waits in the queue with the reason (expired): expected 1, got 1

## main gets a valid certificate again: the waiting message is delivered

```
```
- PASS the waiting message after main's renewal: expected delivered, got delivered
- PASS the queue is empty: expected 0, got 0

Unexpected results: 0
