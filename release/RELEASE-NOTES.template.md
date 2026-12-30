# Release X.Y.Z (YYYY-MM-DD)

Fill in every section; write "none" rather than deleting one. The process:
docs/RELEASE.md, section 5.

## What changed

- (one line per change a client or an installer would notice)

## What the installer must do

- (anything beyond `install/upgrade.sh`: a setting to add, a DNS change, a
  firewall rule; "none" if nothing)

## What the administrator must do

- (a step in the admin interface after the upgrade; "none" if nothing)

## Irreversible steps

- State schema: from N to M (a migration: the state files are rewritten at
  the first start; the safety copy is kept in the configuration volume), or
  "unchanged".
- Mail and queue data formats (the Postfix and Dovecot versions):
  **unchanged** (a rollback keeps the queue, and can keep the mailboxes:
  `rollback.sh --keep-mail`) or **changed** (a rollback restores them from
  the backup taken before the upgrade, `--replace-queue`, and loses what
  arrived in between: docs/UPGRADE.md, section 3).

## Compatibility

- Upgrade from: release `upgrade_from_min` (release-manifest.txt) or later;
  an older release upgrades to it first.
- Rollback to: the previous release, with the backup taken before the upgrade
  (docs/UPGRADE.md, section 3).
- Hosts: as release-manifest.txt (`hosts=`).
- Upstream versions: Postfix, Dovecot, Roundcube as release-manifest.txt
  (`upstream.*`); a change of major version is listed under "What changed".

## Known issues

- (with the workaround; "none" if none)
