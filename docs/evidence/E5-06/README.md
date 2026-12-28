# E5-06 evidence: backup, restore and disk-full behavior

Laptop (Docker Desktop 28.3.3), images `0.0.0-local`, 2026-12-24 to
2026-12-28. Scripts: `install/backup.sh`, `install/restore.sh`,
`install/check-space.sh`; tests: `prototype/tests/e5-06/`; summary:
`docs/FINDINGS-E5.md`, section E5-06.

The **source** is the laptop's test stack (project `contingencia-release`).
The **clean host** is a Docker-in-Docker container with its own engine and
volumes (`prototype/tests/e5-06/drill/`), standing in for a second machine:
the release images are loaded into it from files, as a pull would. The
backups, the test passphrase and the test passwords stay in
`prototype/tests/output/e5-06/data/` (not committed).

| File | What |
|---|---|
| `source.txt`, `large.txt`, `source-*.txt` | the source from empty volumes, then the large state (20 domains, 1000 mailboxes, 3000 stored, 1000 queued) |
| `backup.txt` | the backup of the large state |
| `clean.txt` | the clean host: images loaded, no volume |
| `restore-attempt1-wrong-gid.txt` | first restore: the reconcile wait timed out (the clean host's Docker group was wrong in the test environment file) |
| `restore-attempt2-old-admin.txt` | second restore: the reconcile repair hit F1 (admin picked a helper container) |
| `restore.txt` | the restore with the fixed admin: 94 s |
| `restore-final.txt` | the same restore with the final scripts and admin (206 s on a slow day) |
| `suite-release.txt` | the full suite on the laptop's release stack, then the admin scenarios with the final admin |
| `checks.txt`, `checks-dkim-big01.txt`, `keys-*.txt` | the checks after the restore; key files as SHA-256 hashes only |
| `suite.txt` | the scenario suite against the restored appliance (28 of 29; scenario 71 needs a 21st domain) |
| `race.txt` | applies during helper containers (F1), 6 of 6 |
| `cases.txt` | refusals, failed copies, partial restores |
| `loop.txt` | 20 backup and restore cycles under traffic, 20 of 20 |
| `loop-run1.txt`, `loop-run1-logs/` | the first loop run, whose check counted before the queue was delivered (explained in the findings) |
| `full-*.txt` | disk full per volume on small file systems; `full-config.txt` with the final admin, `full-config-run*` and `full-inodes-run*` earlier runs (the second inode run filled the wrong volume and was stopped; see the findings) |
