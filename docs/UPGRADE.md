# Upgrade and rollback

For the installer (ticket E5-09). Releases and the files they come in:
`docs/RELEASE.md`. Each release's kit goes in its own folder, for example
`/opt/contingency-0.1.0` and `/opt/contingency-0.2.0`. **Keep the earlier
release's folder until the upgrade is done and verified:** the rollback
runs from it.

## 1. Before you start

- Plan a quiet moment. Port 25 refuses connections while the appliance
  restarts (measured: section 5). Sending servers retry, so no mail is lost,
  only delayed.
- The upgrade needs the disk for the new images. The old ones stay until
  you remove them (section 4).
- As root, or as a user of the docker group who can read the settings file
  and the certificate.

## 2. The upgrade

1. **Read the release notes** (`RELEASE-NOTES.md` in the new kit). Do any
   step listed under "What the installer must do". Check "Irreversible
   steps": a schema migration, and whether the mail and queue formats
   changed (that decides the rollback, section 3).
2. **Readiness.** `upgrade.sh` runs `preflight.sh --upgrade` itself. It
   checks the host, that the installation exists, and that the upgrade is
   supported from the installed release. An unsupported jump is refused,
   with the release to upgrade to first: "release 0.3.0 can be installed
   over 0.2.0 or later; this appliance runs 0.1.0 -> upgrade to release
   0.2.0 first".
3. **A backup**, complete (every part) and of the installed release.
   `upgrade.sh` refuses to continue without one younger than 60 minutes
   (`--max-backup-age`). Take it with the backup script, or let `upgrade.sh`
   take it (`--take-backup --backup-args "--encrypt /root/backup-pass"`).
   Upgrading without a backup takes two options (`--no-backup-check
   --i-have-no-backup`) and a loud warning. Do not.
4. **The new images:** from the new release's bundle (`--bundle`), or pulled
   by digest. They are loaded **before** anything stops. The old images stay.
5. **An orderly stop**, volumes kept. `upgrade.sh` never removes a volume,
   an image or a file.
6. **The new release starts**, admin first. If the state schema changed,
   admin **migrates** the state files at its first start. It writes a safety
   copy first, in the configuration volume
   (`migration-safety/schema-<old>-<time>/`). Then it reconciles, and the
   other services start.
7. **`verify-install.sh`** runs.
8. **On a failure** at any step after the stop, `upgrade.sh` stops there,
   says what failed, and prints the rollback command (section 3).

In one command (an offline host; online, leave out `--bundle`):

```
tar -xf contingency-0.2.0.bundle -C /opt
sh /opt/contingency-0.2.0/install/upgrade.sh --env /etc/contingency/.env \
    --backup-dir /var/backups/contingency --bundle /opt/contingency-0.2.0
```

`--dry-run` runs the checks (2, 3, the bundle) and prints the plan, changing
nothing. `--report FILE` keeps the report. Exit status: 0 upgraded and
verified; 3 refused before anything changed; 1 failed after the stop (roll
back); 2 a usage error.

A **single-component release** (for example, only a newer pinned webmail) is
the same procedure. Only the changed service gets a new container; the
others restart on their unchanged images.

## 3. The rollback

To return to the earlier release, after a failed upgrade, or later by
decision. Run it **from the earlier release's kit**:

```
sh /opt/contingency-0.1.0/install/rollback.sh --env /etc/contingency/.env \
    --from /var/backups/contingency/contingency-backup-<time>
```

`--from` is the backup taken before the upgrade (upgrade.sh's report names
it). The steps:

1. Checks: the backup is of this kit's release and project, and its
   checksums are good. This release's images are still on the host;
   otherwise give `--bundle` with its bundle.
2. Stop.
3. `CONTINGENCY_TAG` goes back to the earlier release.
4. **Restore the backup** (`restore.sh --target same --replace`): the
   configuration, the keys, the mailboxes and the webmail database (and the
   queue only as below). A safety copy of each volume it replaces is taken
   first, in `--safety-dir`.
5. Start, admin first, and run `verify-install.sh`.

**The queue is kept** when both releases have the same Postfix version
(their manifests, `upstream.postfix`). Its messages are still to be delivered,
to main and to the internet. Restoring the backup's older queue would lose
the newer ones and relay some a second time. When Postfix differs, the queue
format may differ too, so `rollback.sh` refuses unless you give
`--replace-queue`. The queue then comes back from the backup: the messages
queued since the backup are lost from the appliance (they stay in the safety
copy), and those relayed to main since the backup are relayed again (main
gets duplicates).

**What a full rollback loses: the mailbox copies that arrived after the
backup.** The mail volume goes back to the backup. The copies relayed to main
are safe in main, and the queue's copies still reach it, but the messages are
no longer in the appliance's mailboxes. In E5-09's test, every message
received between the backup and the rollback was missing from the mailbox,
as counted. Keep the window between the backup and the rollback short.

**A rollback that keeps the mail** (`--keep-mail`) restores only the
configuration, the keys and the webmail database. The mailboxes stay as they
are, including what arrived after the upgrade. It is safe only when the two
releases have the **same mail data format**. The release notes say so, and
`rollback.sh` checks it: it compares the Postfix and Dovecot versions in both
manifests and refuses if they differ.

**The earlier release never reads the newer state.** If the new release
migrated the state, the earlier admin refuses those files with a clear
message, and changes nothing: "settings.toml has schema version 2, newer
than this release knows (1)". That is why the rollback restores the
configuration from the backup. The migration's own safety copy is also in
the configuration volume, but `rollback.sh` uses the backup.

Exit status: 0 rolled back and verified; 3 refused, nothing changed; 1 a
step failed (the backup is unchanged; fix the cause, run it again).

## 4. After a successful upgrade

When you are sure (a few days of normal mail):

- remove the earlier release's images: `docker image ls` shows them, by
  digest. `docker image rm` each one of the earlier release's manifest that
  the new release no longer uses;
- remove the earlier kit folder, the `images/` folders of unpacked bundles,
  and old `.env.before-*` files;
- keep the backups as the backup policy says (`docs/OPERATOR-GUIDE.md`).

## 5. Measured (E5-09, the laptop's test host)

Docker-in-Docker test host on a laptop (slower than a server), five
services, one message about every half second during the upgrade.

| | |
|---|---|
| Upgrade, from the start of the script to "UPGRADED" (backup taken by the script, migration, verification) | 37 to 69 s |
| The appliance stopped (stop to every service healthy) | 19 s |
| Port 25 refusing connections (first to last refused attempt of the sender) | 13.3 s; senders retry, nothing is lost |
| Messages lost or duplicated in an upgrade under traffic | none (100 accepted, 100 in the mailbox) |
| A rollback, from the start of the script to "ROLLED BACK" (restore and verification) | 39 to 48 s |
| A rollback keeping the mail (the default when Postfix and Dovecot are the same) | nothing lost: the mail received on the new release is still there |
| A full rollback | the mail received after the backup is gone from the mailboxes (23 of 23 in the test), as section 3 says; its copies to `main` were already sent or wait in the kept queue |
| Mail during a full rollback | port 25 refused connections for 23.4 s. The mail accepted on the new release until the rollback stopped it (32 messages) is gone from the mailboxes like the rest received after the backup; the mail accepted after the restart (49) is kept; a copy still waiting in the kept queue is delivered after the restore (1) |
