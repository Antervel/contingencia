# Runbooks

What to do when something happens. Started by ticket E5-06 (backups,
restores, a full disk); ticket E5-10 adds the others. Every command runs in
the installation folder (where `compose.release.yaml` and `.env` are). The
scripts' own help (`--help`) lists their options; the decisions behind them
are in docs/FINDINGS-E5.md (E5-06).

## 1. Take a backup

When: on the client's schedule (daily is a sensible default), and before
any upgrade or change of host.

1. `sh install/backup.sh --dest /backups --encrypt /root/backup-passphrase --dry-run`
   (shows what it will do: the size, the services it stops and for how long
   at most).
2. `sh install/backup.sh --dest /backups --encrypt /root/backup-passphrase`.
   Mail is not lost meanwhile: during the copy of the queue `mta` refuses
   connections for a few seconds and senders retry; during the copy of the
   mail `imap` and webmail are stopped and the copies wait in the queue.
3. Copy the new folder `/backups/contingency-backup-<time>` off the host
   (docs/SECURITY.md: encrypted, apart from the host, restricted).
4. From time to time, check a backup where it is stored:
   `sh install/restore.sh --from <folder> --decrypt <file> --verify-only`.
   A backup is proved only by a restore: restore one on a spare machine at
   least once a year.

If the script stops with an error, it has started again every service it
stopped; check with `docker compose ps` and read its message. A backup it
did not finish is incomplete, and `restore.sh` refuses it.

## 2. Restore after the loss of the host

When: the host or its disk is lost, and a new host is ready.

1. On the new host: install Docker, then the same release of the appliance
   (the release files, the images), the same `.env` file, the TLS folder and
   the secrets folder. Do **not** start the appliance.
2. Copy the latest backup to the new host.
3. `sh install/restore.sh --from <folder> --decrypt <file> --dry-run`, then
   without `--dry-run`. It checks the backup, restores it, starts the
   appliance and waits for its reconcile; it prints the time of each stage.
4. Check the Status page of the admin interface: "No problems found".
5. Point the mail and the web traffic at the new host (the DNS address
   records, or the client's firewall and web terminator), as for a new
   installation. The DKIM records need **no change**: the keys are the same.
6. Mail that arrived at the old host after the backup was taken is lost with
   it, except what the senders still retry (they retry for days).

The drill of ticket E5-06 (20 domains, 1000 mailboxes, 3000 stored messages,
1000 queued) took 94 seconds for the restore and under 3 minutes in all on
the test machine, against a target of one hour.

## 3. Restore after a failure on the same host

When: one volume is damaged or was deleted (for example `docker compose down
-v` by mistake), the host is otherwise fine.

- **Lost or damaged configuration**: `sh install/restore.sh --from <folder>
  --decrypt <file> --parts config,keys --target same --replace`. A safety
  copy of what it replaces is kept in `./restore-safety`. Mailboxes that were
  added after the backup reappear as **orphaned mail data** on the Status page:
  add them again (their mail is still there) or delete them deliberately.
- **Lost mail volume**: `--parts mail --target same --replace`. The copies that
  arrived after the backup are lost (the originals went to `main`).
- **The queue**: restore it only when the host's own queue is lost, and only
  from the backup that matches the configuration. The script refuses to
  restore a queue onto a queue that still holds messages (the same messages
  could be delivered twice) and onto another configuration (mail for a domain
  that is no longer configured would be sent directly to that domain's own
  servers instead of to `main`).

## 4. A backup was lost or stolen

Follow docs/SECURITY.md, section 2: replace the key of every domain and its
DNS record, have every password changed, take a new backup, record it.

## 5. A volume is filling up

When: `sh install/check-space.sh` (or the check script) reports WARN (less
than 20% free, space or inodes) or CRIT (less than 10%).

1. Find what fills the disk: `docker system df`, and the size of each volume
   (`docker system df -v`). The volumes normally share the host's disk, with
   the images and the container logs.
2. A growing **queue** means `main` has been unreachable: check `main` first
   (the Status page shows the queue). The queue empties when `main` is back.
3. A growing **mail** volume: one mailbox can fill it (there are no quotas).
   Ask the user to delete old mail, or delete the mailbox's mail deliberately.
4. Old images: `docker image prune` removes the images no container uses (the
   previous release's images, once the rollback window is over).
5. What each full volume does (tested in ticket E5-06), so you know what is
   at stake while you free space:
   - queue: new mail is refused with a temporary error (`452 4.3.1`) once
     less than 1.5 times the message size limit is free; out of inodes,
     connections hang until the sender gives up. Either way senders retry,
     and the mail already queued is kept.
   - mail: originals still reach `main`; the copies wait in the queue.
   - config, keys: admin changes fail with nothing changed; mail flows.
6. Once space is freed, mail is accepted again, the queue resumes and the
   waiting copies are stored, with nothing to repair. If the queue held
   messages for a long time, `docker compose exec mta postqueue -f` retries
   them at once instead of at Postfix's next retry.
7. The **host's disk** (the images, the container logs) is not one of these
   volumes and was not filled in the tests. The container logs are capped
   (ticket E5-02), so they cannot fill it on their own; check `docker system
   df` and free images first.
