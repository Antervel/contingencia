# E5-06: Persistence, backup, restore and disk-full behavior

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-02
**Hypotheses covered:** P6, P7

## Context

The appliance holds four kinds of data, with very different values:

| Volume | Content | Loss means |
|---|---|---|
| `config` | the state files (`settings.toml`, `mail.toml`), the journal, the generated files | The appliance forgets its domains and mailboxes. **Rebuildable only from the state files.** |
| `keys` | the DKIM private keys | Mail from the client's domains can no longer be signed until new keys are created **and the DNS records are replaced by a human**. |
| `mail` | the stored copies users read | Users lose the copies of mail that arrived during outages (the originals still reach `main` from the queue, so it is a loss of convenience, not of mail). |
| `queue` | messages waiting for delivery to `main` | **The only copy of those messages may be here.** Losing it loses mail. |
| `webmail-db` | webmail preferences and address book | Users start with default preferences. Acceptable to lose. |

So the queue and the keys are the dangerous ones. A restore that regenerates a key, or that restores a queue **incorrectly** (twice, partly, or against a different state), is worse than no restore.

The operator guide (E4-16) already tested a small restore. This ticket makes backup and restore a **proper, scripted, drilled procedure**, with disk-full behavior proved safe, because a full disk is the most ordinary way for a mail system to lose mail.

## What to do

### Part A: What to back up, and how

1. For each volume, decide and record in `docs/FINDINGS-E5.md`: whether it **must**, **should** or **need not** be backed up; whether it can be backed up **while running** consistently; and what the consistent method is.
   - `config` and `keys`: small, backed up **together**, consistent at a moment between applies. Because the service writes the state atomically (E4-02) and keeps a previous copy, a copy taken during an apply is either old or new, never torn. Confirm, and decide whether the script should take the global apply lock (a status check that no apply is running, or a short wait) to avoid backing up a half-applied set. Recommendation: a copy at a moment with no apply running, checked by the script through the status information.
   - `mail`: a copy of a live mail store can be inconsistent. Research the mailbox server's supported method for consistent copies (its own backup and synchronization command, or a file-level snapshot) and choose. Test that a restore of a backup taken **while mail was arriving** gives a usable store (no corrupt index; the server rebuilds indexes as needed).
   - `queue`: the mail server's queue files must **not** be copied while it runs (the queue is a set of related files that change). Options: stop the mail server briefly for the copy (mail is then refused with a temporary error and **retried by senders**, which is acceptable for a short window), or use a snapshot of the volume at the storage level. Decide and test. The default procedure in the script: **a short, controlled stop of `mta`** with a time limit.
   - `webmail-db`: optional; copy while the container is stopped or via the database's own safe copy.
2. Write `install/backup.sh`:
   - options: the destination folder, which volumes, whether to **stop `mta`** for the queue (default yes), and a **dry-run** mode that prints what it would do;
   - it checks free space at the destination first;
   - it records, in the backup, a **manifest**: the date, the release version of the stack, the image digests, the list of domains and mailbox counts (from the state), the size of each part, and **checksums** of every file;
   - it makes the backup **consistent** per the decisions above, and always **restarts `mta`** even if the copy fails (a trap for errors);
   - it writes the backup into a single dated folder or archive, with owner-only permissions;
   - it **does not delete older backups** (retention is the client's decision; the script only warns when the destination has many);
   - it offers optional **encryption** of the archive with a method and key file the client chooses (the epic owner decides the method; the script supports one well-known method and refuses to write an unencrypted backup of the `keys` volume unless an explicit option is given, with a loud warning).
3. **Backups contain signing keys.** A stolen backup lets an attacker sign mail as the client's domains. Write the guidance (in `docs/SECURITY.md` and the runbooks): encrypt, store apart from the host, restrict access, and what to do if a backup is lost or stolen (replace the keys and DNS records, which is a human process described in the runbook).

### Part B: Restore

4. Write `install/restore.sh`:
   - options: the backup location, which parts to restore, a **dry-run**, and a **target** (a clean host, or the same host after a failure);
   - it **verifies the checksums and the manifest first** and refuses a damaged or incomplete backup;
   - it **refuses to overwrite** a running or non-empty installation unless told explicitly, and, if told, takes a safety copy of what it replaces;
   - it stops the stack, restores the volumes in a safe order (`config` and `keys` first, then `mail`, then `queue`), sets the ownership and permissions the specification requires, and starts the stack;
   - it checks the **release version** in the manifest against the version being run and warns or refuses on a mismatch (restoring a newer backup onto an older release can break state schemas);
   - after the start it waits for `admin`'s **reconcile** (E4-09), then runs the verification (E5-08 `verify-install.sh` where applicable).
5. **Keys are never regenerated during a restore.** Prove it: record the checksums of the key files before, after backup, and after restore. They are identical. The DNS records need **no change**. Prove that a message sent after the restore carries a signature that **verifies against the DNS records already published** (the test DNS records, unchanged).
6. **Restoring the queue.** Restore a backup that contained queued messages while `main` is down, start the stack, then start `main`: every queued message is delivered **exactly once** (count at the sink and compare with the message identifiers; no duplicates, none missing). Test also restoring the queue **without** the matching state (a mismatched set): record what happens, and confirm the restore script prevents it or warns.
7. **Restore drill on a clean host** with the **large state** (20 domains, 1000 mailboxes, plenty of mail and a 1000-message queue): from the backup only, plus the release bundle and the environment file, bring up a working appliance. Measure the time of each stage and the total, and compare it with the target in the epic's open decisions. Run the full verification and a subset of the scenario suite against the restored appliance. Repeat once more at the end of the epic (E5-12 includes it).
8. **Partial restores:** restore only `config` and `keys` (a lost mail volume): the appliance runs, mailboxes are empty, and no errors remain (reconcile creates what is missing). Restore only `mail` onto an installation. Restore `config` from an older backup onto newer data (a mailbox that exists in the mail store and not in the state): the status page shows **orphaned mail data** (E4-09) and nothing is deleted automatically.

### Part C: Disk-full and exhaustion behavior

9. For **each** volume, fill it (or its quota) while the stack is running and record exactly what happens, then free the space and record the recovery. Expected safe behavior, to be confirmed:
   - **`queue` full:** the mail server stops accepting new mail **with a temporary error** (senders retry later), already-queued mail is not damaged, and nothing is lost. The status page and the check script show the condition **before** the volume is completely full (warning threshold) and when it is full.
   - **`mail` full:** delivery of copies fails temporarily; the original messages are **still queued and relayed** (the copy is a convenience); Postfix defers the copy, and the original's delivery is not blocked. **Confirm**: if a failing copy causes the **original** to be rejected or lost, that is a defect of the design to be reported at once (hypothesis P7). Record exactly what happens to a message when the copy cannot be delivered (the copy is a separate message in the queue).
   - **`config` full:** `admin` cannot write a new state; the apply **fails and rolls back** (a failure to write the staging files) without corrupting the previous state; mail services continue unaffected.
   - **`keys` full:** a new key cannot be created; the domain creation fails cleanly.
   - **The host's disk full** (logs, images): record, and rely on the log limits (E5-02).
10. Implement the **free-space guard** (fallback F7 if needed): the check script (E5-07) reports the free space of each volume, with warning and critical thresholds (proposed 20% and 10%), and the status page shows a condition at the same thresholds (a requested small change to E4-14; record it or implement it here if the owner agrees). If the mail server does not stop accepting before the disk is **completely** full on its own, set the mail server's own free-space protection to refuse mail at a safe margin.
11. **Inodes.** A volume can be "full" of small files. Check the inode usage of the mail and queue volumes under the large-queue test, and include inode thresholds in the guard.
12. **Quota on mailboxes** is out of scope (PRD). Record the effect: one mailbox can fill the mail volume, and the guard is the only protection.

## Acceptance criteria

- **P6 PASS:** the restore drill on a clean host brings back a working appliance within the target time; the key files are **byte-identical** to the originals; a message sent afterwards verifies against the unchanged DNS records; queued messages are delivered exactly once; mailboxes, passwords and stored mail work.
- Backups taken **while mail is arriving and applies are idle** restore without corruption (a loop of 20 backup and restore cycles under traffic, with the checks above, passes).
- `backup.sh` and `restore.sh` have dry-run modes, verify checksums, refuse unsafe actions, and always restart `mta` after a backup (shown by failing the copy on purpose).
- The unencrypted-keys refusal works.
- **P7 PASS:** for each volume, the full-disk behavior is the safe one listed above, **no message is lost or silently dropped** (counts at the sink and the queue before and after), and recovery after freeing space needs no manual repair. The result of a **full `mail` volume on the original message** is documented explicitly.
- The free-space and inode guards produce a warning and a critical condition at the thresholds.
- The script and document guidance on protecting backups with keys is written.
- Evidence in `docs/evidence/E5-06/`.

## How to test

```
# Backup under traffic
( while true; do swaks ... --to alice@client.test ...; sleep 1; done ) &
install/backup.sh --dest /backups/test1 --dry-run
install/backup.sh --dest /backups/test1
kill %1

# Restore onto a clean host (second VM)
install/restore.sh --from /backups/test1 --dry-run
install/restore.sh --from /backups/test1
sha256sum /var/lib/docker/volumes/*keys*/_data/*/* > /tmp/keys-after ; diff /tmp/keys-before /tmp/keys-after

# Queue exactly-once
docker compose stop main ; (send 200 messages) ; install/backup.sh ... ; (restore on a clean host) ; start main
prototype/tests/lib/sink.sh count          # 200, no duplicates (compare Message-IDs)

# Disk full (use a small sized volume or a loop device for the test)
fallocate -l <size> /var/lib/docker/volumes/<project>_queue/_data/FILL
docker compose exec mta postqueue -p | tail -1
swaks --server <appliance>:25 ...         # expect a temporary (4xx) refusal
rm /var/lib/docker/volumes/<project>_queue/_data/FILL
```

## Notes and pitfalls

- **A backup is proved only by a restore.** The scripts are not accepted until the drill passes on a **different machine** from the one backed up.
- The queue is the sensitive part. Never copy it while the mail server is running without a storage-level snapshot, and never restore a queue onto a host where the **same messages are still queued** (duplicates are delivered twice). The restore script's safety checks include this.
- Restoring a backup onto the same host while the stack runs is the most common way to cause damage. The script refuses without an explicit option and takes a safety copy.
- Do not rely on a bare file copy of the live mail store. Use the mailbox server's own method, and test.
- "Full" is not a single event. Test the approach to full (the warning), the moment of full (the refusal), and the recovery.

## Outputs

`install/backup.sh`, `install/restore.sh`, the backup and restore decisions, the disk-full behavior table, the guard thresholds, the guidance on protecting keys in backups, restore drill timings in `docs/FINDINGS-E5.md`, evidence in `docs/evidence/E5-06/`, results for P6 and P7.
