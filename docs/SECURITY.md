# Security notes for operators

Started by ticket E5-06 (backups). The security review and threat model of
ticket E5-11 extend this document.

## 1. Backups contain the signing keys

A full backup (`install/backup.sh`) holds the **DKIM private keys** of every
client domain (the `keys` part) and the state with the **password hashes** of
the mailboxes and of the administrator (the `config` part). Whoever reads a
stolen backup can:

- **sign mail as the client's domains**, and receivers will accept the
  signature as genuine until the DNS records are replaced;
- try to guess the passwords from their hashes offline (Argon2id makes this
  slow, not impossible for weak passwords);
- read the stored copies of the mail (the `mail` part) and the messages
  waiting in the queue (the `queue` part).

So a backup is as sensitive as the appliance itself. The rules:

1. **Encrypt.** `install/backup.sh --encrypt FILE` encrypts every archive with
   gpg (AES-256, a passphrase in FILE). The script **refuses** to write the keys
   unencrypted unless `--allow-unencrypted-keys` is given, and then prints a
   warning. Use that option only when the destination is itself encrypted and
   access-controlled (an encrypted disk that only the operators can open).
2. **Keep the passphrase apart from the backups.** A passphrase file next to
   the backups protects nothing. Store it in the client's password manager or
   safe; the restore needs it, so losing it loses the backups.
3. **Store the backups apart from the host.** A backup on the appliance's own
   disk does not survive the loss of that disk, and a person who has broken
   into the host has it too. Copy each backup to another machine or to storage
   the appliance host cannot delete from (the client chooses).
4. **Restrict access.** The backup folders are owner-only (mode 700, files
   600); keep them so on the storage they are copied to. Only the people who
   administer the appliance should be able to read them.
5. **Retention is the client's decision.** The script never deletes a backup.
   Old backups hold old keys and old password hashes: delete them on purpose,
   on the schedule the client sets.

## 2. If a backup is lost or stolen

Treat it as a compromise of the signing keys. The procedure (a human process,
because the DNS records are changed by a person) is in
[RUNBOOKS.md](RUNBOOKS.md), "A backup was lost or stolen". In short:

1. Replace the **key** of every client domain, and publish each new DKIM
   record in the domain's DNS in place of the old one. The admin interface
   creates a new key only for a domain whose key is **missing** (finding
   E5-06-F3), so for each domain: remove its key folder
   (`docker compose exec admin rm -r /data/dkim-keys/<domain>`), then on the
   domain page **Create a new key**, then replace the DKIM record in DNS.
   The selector stays the same, so between the new key and the new record,
   mail from that domain carries a signature that does not verify: do it at
   a quiet time, one domain after the other.
2. Have every mailbox user **change their password** (and change the
   administrator's password), because the hashes were in the backup.
3. Take a **new backup** at once and destroy the copies of the lost one that
   are still under control.
4. Record what was lost, when, and what was done.
