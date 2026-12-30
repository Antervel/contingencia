| Case | Wanted exit | Exit | Result | Time | The line that matched |
|---|---|---|---|---|---|
| bundle-check | 0 | 0 | PASS | 8s | CHECKED (nothing loaded) |
| bundle-damaged | 1 | 1 | PASS | 5s | REFUSED: /tmp/bd/contingency-0.1.0.bundle does not match its checksum in /tmp/bd/contingency-0.1.0.bundle.sha256: copy it again |
| bundle-damaged-inside | 1 | 1 | PASS | 2s | REFUSED: a file of the bundle does not match its checksum (above): copy the bundle again |
| bundle-truncated | 1 | 1 | PASS | 16s | REFUSED: /tmp/bd/short.bundle cannot be unpacked (damaged or incomplete): copy it again |
| bundle-other-digest | 1 | 1 | PASS | 6s | REFUSED: the bundle does not hold antervel/contingencia/admin at the digest the release lists (sha256:21920c59d6254157d096eb0b59a40693a187b790483553556a32cd6c25216c12): i |
| bundle-nothing-of-other-digest | | | PASS | | none |
| offline-no-network | 1 | 1 | PASS | 5s | no route to the registry or the internet (docker run --network none) |
| offline-preflight | 0 | 0 | PASS | 2s | READY (read the warnings above) |
| offline-install | 0 | 0 | PASS | 53s | === Step 7 of 7: next steps |
| offline-mirror-added | | | PASS | | CONTINGENCY_IMAGE_MIRROR=127.0.0.1:47500 |
| offline-images-by-digest | | | PASS | | 127.0.0.1:47500/antervel/contingencia/admin@sha256:ef5d44c09d09b83992d99f8cffbed92b12eaccbc9259277f7e1eb692991330a3 |
| offline-verify | 0 | 0 | PASS | 6s | THE INSTALLATION WORKS |
| offline-verify-domain | 0 | 0 | PASS | 6s | THE INSTALLATION WORKS |
| offline-mail | | | PASS | | run seed: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| up-skip-level | 3 | 3 | PASS | 2s | FAIL release: release 0.3.0 can be installed over 0.2.0 or later; this appliance runs 0.1.0 |
| up-no-backup | 3 | 3 | PASS | 1s | 12:20:13 REFUSED: no complete backup of release 0.1.0 younger than 60 minutes in /backups: take one (--take-backup, or backup.sh), then run this again |
| up-no-check-alone | 3 | 3 | PASS | 2s | 12:20:15 REFUSED: --no-backup-check also needs --i-have-no-backup |
| up-backup | 0 | 0 | PASS | 17s | backup: writing /backups/contingency-backup-20261230T122017Z |
| up-old-backup | 3 | 3 | PASS | 2s | 12:20:33 REFUSED: no complete backup of release 0.1.0 younger than 60 minutes in /backups-old: take one (--take-backup, or backup.sh), then run this again |
| up-dry-run | 0 | 0 | PASS | 4s | 12:20:38 DRY RUN: would set CONTINGENCY_TAG=0.2.0, stop the appliance (volumes kept), start release 0.2.0 (admin first), and run verify-install.sh |
| up-dry-run-changed-nothing | | | PASS | | unchanged: the same containers, CONTINGENCY_TAG=0.1.0 |
| up-0.2.0 | 0 | 0 | PASS | 36s | 12:21:30 UPGRADED from release 0.1.0 to release 0.2.0 and verified |
| up-traffic | | | PASS | | run up1: accepted 92, refused attempts 13, refusal window 13.2 s, copies in the mailbox 92, missing 0, duplicated 0, unexpected 0 |
| up-window | | | PASS | | 12:21:25 every service is healthy: the appliance was stopped for 21 s (port 25 refused connections meanwhile; senders retry) |
| up-migrated | | | PASS | | 12:21:12 admin: [2m2026-12-30T12:21:09.258194Z[0m [32m INFO[0m the state was migrated to the schema of this release [3mfrom[0m[2m=[0m1 [3mto[0m[2m=[0m2 [3msa |
| up-schema-2 | | | PASS | | schema_version = 2 |
| up-safety-copy | | | PASS | | /c/migration-safety/schema-1-2026-12-30T12-21-09Z/settings.toml: schema_version = 1 |
| up-kept-keys-settings-mail-volumes | | | PASS | | the signing keys, the settings (but the schema), mail.toml and the volume list are unchanged |
| up-seed-kept | | | PASS | | run seed: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| up-old-images-kept | | | PASS | | kept: every image of release 0.1.0 is still on the host |
| up-tag | | | PASS | | CONTINGENCY_TAG=0.2.0 |
| between1-received | | | PASS | | run between1: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| newer-schema-refused | 1 | 1 | PASS | 2s | [2m2026-12-30T12:22:17.981524Z[0m [31mERROR[0m the state cannot be used [3merror[0m[2m=[0msettings.toml has schema version 2, newer than this release knows (1): i |
| newer-schema-unchanged | | | PASS | | schema_version = 2 |
| rb-keep-mail | 0 | 0 | PASS | 35s | 12:22:55 ROLLED BACK to release 0.1.0 and verified in 35 s |
| rb-keep-mail-schema-1 | | | PASS | | schema_version = 1 |
| rb-keep-mail-up1 | | | PASS | | run up1: accepted 92, refused attempts 13, refusal window 13.2 s, copies in the mailbox 92, missing 0, duplicated 0, unexpected 0 |
| rb-keep-mail-between1 | | | PASS | | run between1: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| rb-keep-mail-state | | | PASS | | the keys, settings, mail.toml and volumes are those of before the upgrade |
| up2-0.2.0 | 0 | 0 | PASS | 54s | 12:23:52 UPGRADED from release 0.1.0 to release 0.2.0 and verified |
| between2-received | | | PASS | | run between2: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| rb-full | 0 | 1 | FAIL | 17s | (no line matched: ROLLED BACK to release 0.1.0 and verified) |
| rb-full-between2-lost | | | FAIL | | run between2: accepted 0, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 22 |
| rb-full-traffic-during | | | FAIL | | run rb2: accepted 0, refused attempts 0, refusal window 0.0 s, copies in the mailbox 180, missing 0, duplicated 1, unexpected 29 |
| rb-full-up1-kept | | | FAIL | | run up1: accepted 0, refused attempts 0, refusal window 0.0 s, copies in the mailbox 105, missing 0, duplicated 1, unexpected 92 |
