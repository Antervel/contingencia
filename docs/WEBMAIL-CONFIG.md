# Webmail installer reference — Contingency Mail Appliance

Applies to: webmail of the Contingency Mail Appliance (Epic 3, webmail).
Last checked: 2026-11-29 against the pinned configuration of this repository.
Pinned image: `roundcube/roundcubemail:1.7.7-apache@sha256:65a1481cbf7517c35c1eb8e3ff533839fcce05dfb0c88de27bc6b1d1d09b1894`.

## 1. What this container is

- The `webmail` service runs the **official Roundcube image** (Apache variant,
  tag `1.7.7-apache`, digest-pinned in `compose.yaml` and `compose.release.yaml`).
  The appliance does **not** build or modify this image.
- All appliance-specific behavior lives in the mounted configuration folder
  `./webmail/config/` → container path `/var/roundcube/config/` (read-only).
- The database is the named volume `webmail-db` (`/var/roundcube/db/`, SQLite).
- The mail it sends is relayed through the `mta` service (Postfix, submission
  port 587, DKIM signing through the `dkim` milter) and delivered to the fake
  `main` sink during the prototype.

## 2. Settings that must be set per deployment

| Setting | Value in this repository | What it does | What happens if wrong |
|---|---|---|---|
| SSL terminator address (trusted proxy) | `CONTINGENCY_TRUSTED_PROXY`: `terminator` (stack, resolved by name) / real address at client | Name or IP of the terminator, resolved to its address by `webmail/config/20-proxy.inc.php`; Roundcube must trust it for the forwarded headers | Without it, every user appears as the terminator and secure cookies/redirects misbehave |
| Host name users will use | `webmail.test` (terminator cert) | Host for the login page/redirects | Wrong host → redirect loops or lost sessions |
| Default interface language | epic-owner decision pending (E3-12) | Language of the login/compose pages | Cosmetic, but must be chosen |
| Message size limit | **10240000 bytes (10 MB)** final message size; attachment limit ≈ 7.3 MB (max/1.33) | Roundcube `max_message_size` and Postfix `message_size_limit` | Larger messages must not be accepted: `main` may refuse them later and the bounce would go to the sender after the outage |
| Session lifetime | 1440 min (24 h) | Roundcube `session_lifetime` | Too short → users lose drafts mid-compose |

## 3. What the SSL terminator must do

The test terminator (`prototype/terminator/nginx.conf`, container `terminator`,
profile `test`) terminates HTTPS and forwards plain HTTP to the webmail
container:

- terminates TLS, serves the app at the root path;
- sets `X-Forwarded-Host`, `X-Forwarded-Proto: https`, `X-Forwarded-For`,
  `X-Real-IP`, overwriting any client-supplied values;
- `client_max_body_size 12m;` (set in this repository; must be at least the
  message limit plus headroom).

For a real deployment the installer must: terminate HTTPS; forward plain HTTP to
port 80 of the webmail container; set and **overwrite** the forwarding headers; set
`client_max_body_size` to at least the message limit plus headroom; use timeouts
long enough for a large upload (PHP `max_execution_time`, nginx `client_body_timeout`).

## 4. Network rules

- The webmail container's port 80 is reachable **only** from the terminator
  (private network). The terminator is the only published path (prototype:
  `127.0.0.1:8443`).

## 5. What to check on `main`

- `main` must accept mail relayed from the appliance and its maximum message size
  must be at least the appliance limit (the prototype uses Mailpit as the sink;
  the real `main` is checked by the installer).

## 6. First-start checklist

```
docker compose up -d webmail
docker compose ps webmail            # healthy
curl -sk -o /dev/null -w '%{http_code}\n' https://localhost:8443/    # 200 through terminator
```

## 7. Upgrade procedure and rollback (from E3-09)

1. Back up the `webmail-db` volume.
2. Read the release notes of the new Roundcube image.
3. Change the pinned tag/digest in `compose.yaml` and `compose.release.yaml`.
4. `docker compose up -d webmail`.
5. Run the scenario suite (scenarios 01-67) and re-check the hypotheses.
6. Rollback: restore the old tag and the backed-up volume.

Upgrades are deliberate and never automatic; the image is pinned.

## 8. Backup guidance

The webmail database (SQLite on the `webmail-db` volume) holds user preferences,
the personal address book and sessions — **not** the mail itself (the mail lives in
the `mail` volume via the `main` sink/Mailpit and the imap `mail` volume). Losing
the database means default preferences and an empty address book after restart.

## 9. Troubleshooting table

| Symptom | Likely cause | Check |
|---|---|---|
| Redirect loop on login | proxy/trusted-proxy settings | E3-02 findings |
| Login always fails | IMAP down or wrong user-name form | webmail logs |
| "Message sent but nothing arrives" | queue | `postqueue -p` |
| Cannot send | signer down / rate limit | E3-07 error text |
| Blank page | logs | webmail logs |
| Large attachment fails | limits | E3-10 |

---

*Checked against the pinned configuration of this repository on 2026-11-29. See
`docs/FINDINGS-E3.md` for the results of the checks and the go/no-go.*
