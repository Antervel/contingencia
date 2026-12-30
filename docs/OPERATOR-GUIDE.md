# Contingency Mail Appliance: operator guide

This guide is for the administrator of the appliance and, in its emergency
chapters, for the installer or a technical person.

## 1. What the appliance does

1. While the client's main mail server (`main`) is down, the appliance accepts
   mail for the client's domains.
2. It keeps every message in a queue and delivers it to `main` when `main` is
   back: no mail is lost.
3. It keeps a readable copy of each message in the user's mailbox, read in
   webmail.
4. Users can send mail from webmail with their normal address; the appliance
   signs it (DKIM).
5. Everything is managed from this web interface.

It does **not**: replace `main`, synchronise with `main` (mailboxes and
passwords are its own), or filter spam or viruses.

## 2. First start

The installation kit (`install/preflight.sh`, `install/install.sh`,
`install/verify-install.sh`; installation guide, E5-13) creates the
administrator in one of two ways; the installer chooses.

- **Generated initial password** (the kit's default). `install.sh` generates
  a password, shows it **once** at the end of its run, and deletes its file
  once the admin service has stored it hashed. Log in with it, then go to
  **Settings**: set the **address of the main mail server** (it is empty) and
  check the DKIM selector before adding the first domain; change the password
  there too.
- **Setup code** (`install.sh --no-password`). At its first start the service
  prints a one-time code to its log:

  ```
  docker compose logs admin | grep "setup code"
  ```

  Open the interface (`http://127.0.0.1:8080` on the appliance host in the
  release stack) and you land on **First-run setup**. Enter the code and fill
  in the form. Five wrong codes lock the page until the service is restarted
  (`docker compose restart admin`, then read the new code from the log).
- **Your own initial password file**: `admin-password` in the secrets folder
  (`CONTINGENCY_SECRETS_DIR`), owned by uid 9999, mode 0400, before
  `install.sh` runs. As with the generated password, the administrator is
  created at start with default settings, the setup page is never offered,
  and you go straight to **Log in**; set the main server's address on the
  **Settings** page, and delete the file.

The setup form:

| Field | What to enter |
|---|---|
| Setup code | The code from the log. |
| Administrator password (twice) | At least 10 characters. |
| Public host name of the appliance | The name other mail servers see, for example `backup.example.com`. |
| Address of the main mail server | The host name of `main`. A wrong address cannot be detected: queued mail would stay in the queue. |
| DKIM selector | Default `backup`. It **must differ** from the selector `main` uses: look at the `DKIM-Signature` header of a message `main` sent, the value after `s=`. It is fixed once the first domain exists. |
| Queue lifetime in days | Default 100: how long mail waits for `main` before it is returned to the sender. |
| Recipient policy | **Accept mail for any address in a client domain** (recommended: no mail is lost for addresses not listed here) or **Accept mail only for listed mailboxes and catch-all domains**. With "any address", mail for an address that `main` does not know is accepted, kept in the queue while `main` refuses it, and returned to its envelope sender when the queue lifetime ends; that sender may be forged (backscatter). "Listed only" refuses such mail during delivery instead, so nothing is returned. |
| Sending rate limit | Default 1 message per second, shared by all webmail users. |
| Internal domain | Shown read-only: set at install time. |

Press **Create the administrator and apply**. The page then says
"The administrator was created and the configuration was applied and
verified", with a link to **Log in**. If it says the configuration could not
be applied, log in and press **Re-apply from the saved state** on the
**Status** page.

## 3. Adding a domain

1. **Domains**, then **Add a domain**.
2. Enter the name (for example `client.com`). Optionally tick the catch-all
   and give its password (see section 6).
3. **Continue**: the next page says what will happen ("A signing key will be
   created for client.com. The mail server will accept mail for it...") and
   which services reload. Press **Apply**.
4. The result page says "Applied and verified" (or what failed; nothing is
   then changed).

Then, **in DNS** (the appliance cannot do this, and cannot check it): open the
domain page; the **DNS records** section shows:

- **DKIM record**: a TXT record named `<selector>._domainkey.<domain>`.
  Publish the value exactly as shown; most providers split long values into
  strings of at most 255 characters themselves.
- **SPF**: **add** the appliance to the domain's existing SPF record (for
  example `a:backup.example.com` before `-all` or `~all`). Never replace the
  record.
- **DMARC**: leave an existing DMARC record as it is.
- **MX**: `main` keeps the lowest number (highest priority); the appliance gets
  a higher number, so it only receives mail while `main` is down. Reverse DNS
  of the appliance's address should name its public host name.

How do I know it works? Send a message to an address of the domain while
`main` is reachable: it is delivered to `main`; with a mailbox for that
address, a copy appears in its webmail.

## 4. Mailboxes

**One at a time**: on the domain page, **manage the mailboxes**. The table
lists the addresses (search and pages for large lists).

- **Add a mailbox**: the name before `@domain`, and the password twice, or
  tick **Generate a password**. **Continue**, then **Apply**.
- **Change**: the new password twice, or **Generate one**.
- **Delete**: tick the box stating that the stored mail is destroyed, then
  **Delete**.

**In bulk**: **Bulk edit** opens a text area. **Start from the current list**
fills it with the current addresses and empty passwords. The list is the
**whole set** of mailboxes of the domain: a mailbox that is not listed is
deleted with its stored mail (the preview shows it first). There is one mode
only: the list replaces the domain's mailboxes.

Format, one mailbox per line: the name (or the full address), a comma, the
password.

```
# a comment line
anna,Anna-password-2026
ben@client.com,Ben-password-2026
carla,"pass, with ""quotes"" and a comma"
dora,
```

- `carla`: a password with a comma, quotes or spaces at its ends goes in double
  quotes; a quote inside is written twice.
- `dora,` with nothing after the comma keeps dora's current password (a new
  mailbox needs a password).
- Lines starting with `#` and empty lines are ignored; at most 1000 mailboxes.
- The catch-all mailbox is not part of the list.

**Preview** checks the whole list first. A mistake is shown with its line, for
example `Line 2: zoe@other.com belongs to other.com, not to client.com; a line
for another domain is not allowed.` Nothing changes until the list is correct.
The preview then shows how many mailboxes will be created, changed, deleted
and left alone, lists the deletions ("These mailboxes and all their stored mail
will be destroyed"), and never shows a password. With deletions, type their
number, then press **Apply**. If the mailboxes changed meanwhile, the
confirmation is refused ("please preview again").

## 5. Passwords

- At least 10 characters; any characters are accepted.
- A generated password is shown **once**, on the result page, with "Copy it
  now: it will not be shown again". It is never stored in readable form.
- Passwords cannot be read back, only set again.
- The administrator's password is changed on **Settings** (the current password
  is needed); every other session is then ended.

## 6. The catch-all

A domain's catch-all copies mail for addresses that have **no mailbox** into
one catch-all mailbox (`_catchall@domain`, read in webmail with its own
password). Addresses with their own mailbox are not also copied there.

On the domain page: **Turn the catch-all on** (its password twice), **Change
the catch-all password**, or **Turn the catch-all off**, which deletes the
catch-all mailbox and its stored mail.

## 7. Deleting

- A **mailbox**: its stored mail is destroyed; from then on mail for the address
  is only relayed to `main` (or goes to the catch-all if it is on).
- A **domain** (**Delete this domain**, then type its name): all its mailboxes
  and their mail, the catch-all mailbox, and its signing key are destroyed.
  Remove its DKIM record from DNS afterwards.

Neither can be undone. A domain cannot be renamed: add the new one, create the
mailboxes, then delete the old one.

## 8. Settings

| Setting | Effect of a wrong value |
|---|---|
| Public host name | Other servers may distrust the appliance. |
| Address of the main mail server | Queued mail is never delivered (the checks cannot see it). |
| Queue lifetime | Too short: mail is returned to senders while `main` is still down. |
| Recipient policy | "Listed only" refuses mail for unlisted addresses. |
| Sending rate limit | Too low: webmail users wait to send. |
| DKIM selector | Fixed once a domain exists (a new one would invalidate every published record). |
| Internal domain | Never changeable: it is part of every mailbox's internal name; a change is a manual migration. |

**Save and apply** shows the planned change and applies it. If the settings
changed since the page was opened, the save is refused: reload the page.

## 9. The status page

Read from the top: the **Conditions** (or "No problems found" with the time of
the check), then the components, the queue, the actions, the recent logs, the
last applies and the appliance facts. A banner on every page points here when a
condition needs attention.

| Condition | What to do |
|---|---|
| The system is inconsistent: a rollback failed | **Re-apply from the saved state**. |
| The state file is invalid | Correct the file (section 11), then **Re-apply**. |
| The live configuration differs from the saved state | **Re-apply from the saved state**. |
| The signing key of a domain is missing | On the domain page, **Create a new key**, then publish the new DKIM record. |
| Keys with no domain | Never deleted automatically; delete them by hand if not needed (section 11). |
| Mail data of mailboxes that do not exist | Never deleted automatically (section 11). |
| Mailbox deletions are not finished | **Re-apply**. |
| The container system cannot be reached / a component is not running | Check Docker on the host; start the component (`docker compose up -d`). |
| A change is being applied now | Wait. |

**Flush the queue** when `main` is back: it asks the mail server to deliver now;
nothing is deleted. **Check now** re-checks without changing anything. There
are no restart buttons on purpose.

## 10. When a change fails

- "Failed, rolled back and verified": **nothing changed**; the reason is shown.
- "Failed and rollback failed": the system needs a repair: **Re-apply from the
  saved state** on the Status page.
- An unexpected error shows an **error code**. Send it to support with the last
  lines of the journal (section 11).

## 11. Emergency procedures (technical person)

The state lives in the config volume, mounted in the admin container at
`/data/config`:

- `settings.toml`, `mail.toml`: the source of truth, plain text.
- `journal`: the last applies (format in `docs/JOURNAL.md`):
  `docker compose exec admin tail -n 40 /data/config/journal`.
- `generated/`: files rendered from the state (rebuilt by re-apply; do not edit).

Hand-edit the state: copy `mail.toml` out, edit it, check it, copy it back, and
press **Re-apply** (or restart the admin service, which reconciles at start):

```
docker compose cp admin:/data/config/mail.toml ./mail.toml
# edit mail.toml
docker compose cp ./mail.toml admin:/data/config/mail.toml
```

An invalid file is refused with the list of problems on the Status page and
nothing is changed; the mail services keep running.

Lost administrator password:

```
printf '%s\n' 'New-admin-password-1' | docker compose exec -T admin admin set-admin-password
```

The queue: `docker compose exec mta postqueue -p`.

Orphaned mail data (listed on the Status page): delete one mailbox folder
deliberately with the fixed helper:
`docker compose exec imap delete-mailbox <domain> <name>`.
An orphaned key folder: `docker compose exec admin rm -r /data/dkim-keys/<domain>`
(only if the domain will never come back: its DNS record no longer matches).

Restart a component (there is no button): `docker compose restart <service>`.

## 12. Backups and restore

Use the scripts (ticket E5-06; the decisions behind them are in
docs/FINDINGS-E5.md). Run them from the installation folder (where
`compose.release.yaml` and `.env` are).

| Volume | Holds | Back up | How the script copies it |
|---|---|---|---|
| config | the state (domains, mailboxes, password hashes), the journal, the generated files | **must** | while running, between applies (it waits for an apply to end) |
| dkim-keys | the DKIM private keys | **must** (losing them means new DNS records) | together with config |
| queue | mail waiting for `main`: possibly its only copy | **must** when not empty | during a short stop of `mta` (port 25 refuses connections; senders retry) |
| mail | the stored copies users read | **should** | during a short stop of `imap` and webmail (copies wait in the queue) |
| webmail-db | webmail preferences and contacts | need not (optional) | while webmail is stopped |

**Back up** (the passphrase file is yours to choose and to keep apart from
the backups; docs/SECURITY.md):

    sh install/backup.sh --dest /backups --encrypt /root/backup-passphrase --dry-run
    sh install/backup.sh --dest /backups --encrypt /root/backup-passphrase

It writes `/backups/contingency-backup-<time>/` (owner-only): one archive per
part, a `MANIFEST` (release, images, domains and mailbox counts, sizes) and
checksums of every file. It refuses to write the keys unencrypted unless
`--allow-unencrypted-keys` is given. Every service it stops is started again,
also after an error. It never deletes an older backup. Copy the folder off
the host. Check a backup at any time with
`sh install/restore.sh --from <folder> --decrypt <file> --verify-only`.

**Restore** onto a clean host: install the same release (the images, the
release files, the `.env` file, the TLS folder and the secrets folder), then:

    sh install/restore.sh --from /backups/contingency-backup-<time> --decrypt <file> --dry-run
    sh install/restore.sh --from /backups/contingency-backup-<time> --decrypt <file>

It checks every checksum first and refuses a damaged backup, a backup of a
different release, and a host that already holds data. It restores config
and keys, then mail, then queue, starts the appliance and waits for its
reconcile. The keys come back byte for byte: **the DNS records need no
change**. To restore onto the same host after a failure, add `--target same
--replace`: a safety copy of every volume it replaces is taken first. It
refuses to restore a queue onto a host whose queue still holds messages (they
could be delivered twice), and a queue without the configuration it was
backed up with. A restore of `--parts config,keys` alone (a lost mail volume)
gives a working appliance with empty mailboxes.

**Free space**: `sh install/check-space.sh` prints the free space and inodes of
each volume (warning below 20%, critical below 10%). The volumes normally
share the host's disk. What a full volume does (tested, ticket E5-06):

- **queue**: when less than 1.5 times the message size limit is free, `mta`
  refuses new mail with `452 4.3.1 Insufficient system storage` and senders
  retry later. The queued mail is kept and delivered once `main` is back. When
  the queue's disk runs out of **inodes** instead, new connections are not
  refused but wait until the sender gives up (also a temporary failure, so the
  sender retries); `check-space.sh` reports it as CRIT.
- **mail**: the original still goes to `main`; the copy waits in the queue and
  is stored once space is freed.
- **config** or **keys**: a change in the admin UI fails with nothing
  changed; mail keeps flowing. Retry the change once space is freed.

In every case, freeing space is enough: nothing needs repairing.

The volumes are named `<project>_config`, `<project>_dkim-keys`,
`<project>_mail`, `<project>_queue` and `<project>_webmail-db`. `docker compose
down` keeps them. **Never run `docker compose down -v`** (or `docker volume
rm`/`prune` on them): it deletes the mailboxes, the queue, the keys and the
state, with no confirmation.

## 13. Upgrading (technical person)

An upgrade is always to a whole **release** (`docs/RELEASE.md`), with the new
release's kit: `install/upgrade.sh`, after a backup. The procedure, and the
rollback with `install/rollback.sh` from the earlier release's kit:
`docs/UPGRADE.md`. Do not change `CONTINGENCY_TAG` or the images by hand: a
release pins every image by digest, and the scripts check the upgrade path,
the backup and the result. The state, the keys and the mail are kept; if the
state schema changes, admin migrates it at its first start, after a safety
copy. Sessions are lost (log in again). Afterwards check the Status page:
"No problems found".

## 14. Security notes

- Choose a strong administrator password; nobody else needs it.
- The interface is plain HTTP and must stay on the internal network (the release
  stack publishes it on 127.0.0.1 only).
- The admin service controls the other containers through the Docker socket: it
  is the most powerful part of the appliance. Only the people who administer the
  appliance should reach it.

## 15. Troubleshooting

| Symptom | Likely cause | What to check |
|---|---|---|
| Cannot log in | Wrong password, or the throttle after failed logins | Wait (at most 30 s, or 5 minutes after many failures from the same address); reset the password (section 11). |
| Setup code lost | | `docker compose restart admin`, then read the new code in the log. |
| A domain was added but mail does not arrive | The MX records were not changed | DNS (a human matter). |
| Sent mail fails DKIM at the receiver | The DKIM record is not published or differs | The domain page's record against DNS. |
| Mail waits in the queue | `main` is down or its address is wrong | Settings; **Flush the queue** once `main` is back. |
| A condition stays on the Status page | | The table in section 9. |

## 16. Monitoring (technical person)

`install/check.sh` is the appliance's health check for your monitoring
system. It only reads: it starts, stops and writes nothing. Run it from the
installation folder, as a user in the `docker` group (no root needed):

    sh install/check.sh                      # one status line
    sh install/check.sh --detail             # one line per check, then the status line
    sh install/check.sh --backup-dir /backups --backup-days 2

It prints one line, for example `OK: main reachable; queue empty`, and exits
with the standard monitoring codes: **0 OK, 1 WARNING, 2 CRITICAL, 3 UNKNOWN**
(the check could not run). It takes under 10 seconds. What each message means
and what to do: docs/RUNBOOKS.md, section 6.

**During an outage of `main` it stays OK** (`OK: main unreachable; queue 120
(oldest 95 min)`): holding the mail is what the appliance is for. Read the
text to see the outage: a dashboard can show "main unreachable" without an
alarm. The age of the queue is an alarm only while `main` accepts
connections (mail should then be leaving): warning at 60 minutes, critical
at 24 hours (`--queue-warn`, `--queue-crit`, in minutes).

Connecting it:

- **Nagios, Icinga, Zabbix agent, Checkmk, Sensu** and most others run a
  command and read its exit code and first line: define a check command
  `sh /path/to/install/check.sh` (or `cd /path && sh install/check.sh`),
  every 5 minutes, run by a user in the `docker` group.
- **Without a monitoring system:** a scheduled job that sends a message when
  the result is not OK. The message **must not go through the appliance**:
  the appliance may be the thing that is broken, and its alarm would wait in
  its own queue. Use another path: a webhook, a chat service, or the
  company's normal mail server. For example, in the crontab of a user in the
  `docker` group:

      */5 * * * * cd /opt/contingency && out=$(sh install/check.sh) || \
          curl -fsS --max-time 10 -d "backup mail server: $out" https://alerts.example.invalid/hook

  (`alerts.example.invalid` stands for your alerting service.)
- A check right during a backup sees the stopped services (CRITICAL for
  some seconds). Schedule the backup and the check apart, or accept one
  failed check during the backup window; the check after it is OK.

Thresholds: `--cert-warn 21 --cert-crit 7` (days), `--space-warn 20
--space-crit 10` (% free, space or inodes), `--no-clock` where the host has
neither `timedatectl` nor `chronyc`. `--help` lists all.

---

Version 0.1.0 of the admin service; commands checked against the prototype
stack on 2026-12-19. Not yet followed by a person who did not write it (E4-16,
step 2).
