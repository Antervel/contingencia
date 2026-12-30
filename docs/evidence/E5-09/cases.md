| Case | Wanted exit | Exit | Result | Time | The line that matched |
|---|---|---|---|---|---|
| bundle-check | 0 | 0 | PASS | 10s | CHECKED (nothing loaded) |
| bundle-damaged | 1 | 1 | PASS | 4s | REFUSED: /tmp/bd/contingency-0.1.0.bundle does not match its checksum in /tmp/bd/contingency-0.1.0.bundle.sha256: copy it again |
| bundle-damaged-inside | 1 | 1 | PASS | 1s | REFUSED: a file of the bundle does not match its checksum (above): copy the bundle again |
| bundle-truncated | 1 | 1 | PASS | 18s | REFUSED: /tmp/bd/short.bundle cannot be unpacked (damaged or incomplete): copy it again |
| bundle-other-digest | 1 | 1 | PASS | 5s | REFUSED: the bundle does not hold antervel/contingencia/admin at the digest the release lists (sha256:21920c59d6254157d096eb0b59a40693a187b790483553556a32cd6c25216c12): i |
| bundle-nothing-of-other-digest | | | PASS | | none |
| offline-no-network | 1 | 1 | PASS | 6s | no route to the registry or the internet (docker run --network none) |
| offline-preflight | 0 | 0 | PASS | 2s | READY (read the warnings above) |
| offline-install | 0 | 0 | PASS | 57s | === Step 7 of 7: next steps |
| offline-mirror-added | | | PASS | | CONTINGENCY_IMAGE_MIRROR=127.0.0.1:47500 |
| offline-images-by-digest | | | PASS | | 127.0.0.1:47500/antervel/contingencia/admin@sha256:ef5d44c09d09b83992d99f8cffbed92b12eaccbc9259277f7e1eb692991330a3 |
| offline-verify | 0 | 0 | PASS | 8s | THE INSTALLATION WORKS |
| offline-verify-domain | 0 | 0 | PASS | 8s | THE INSTALLATION WORKS |
| offline-mail | | | PASS | | run seed: accepted 23, refused attempts 0, refusal window 0.0 s, copies in the mailbox 23, missing 0, duplicated 0, unexpected 0 |
| up-skip-level | 3 | 3 | PASS | 2s | FAIL release: release 0.3.0 can be installed over 0.2.0 or later; this appliance runs 0.1.0 |
| up-no-backup | 3 | 3 | PASS | 2s | 21:09:36 REFUSED: no complete backup of release 0.1.0 younger than 60 minutes in /backups: take one (--take-backup, or backup.sh), then run this again |
| up-no-check-alone | 3 | 3 | PASS | 2s | 21:09:38 REFUSED: --no-backup-check also needs --i-have-no-backup |
| up-backup | 0 | 0 | PASS | 17s | backup: writing /backups/contingency-backup-20261230T210941Z |
| up-old-backup | 3 | 3 | PASS | 1s | 21:09:56 REFUSED: no complete backup of release 0.1.0 younger than 60 minutes in /backups-old: take one (--take-backup, or backup.sh), then run this again |
| up-dry-run | 0 | 0 | PASS | 5s | 21:10:02 DRY RUN: would set CONTINGENCY_TAG=0.2.0, stop the appliance (volumes kept), start release 0.2.0 (admin first), and run verify-install.sh |
| up-dry-run-changed-nothing | | | PASS | | unchanged: the same containers, CONTINGENCY_TAG=0.1.0 |
| up-0.2.0 | 0 | 0 | PASS | 37s | 21:10:56 UPGRADED from release 0.1.0 to release 0.2.0 and verified |
| up-traffic | | | PASS | | run up1: accepted 100, refused attempts 13, refusal window 13.3 s, copies in the mailbox 100, missing 0, duplicated 0, unexpected 0 |
| up-window | | | PASS | | 21:10:49 every service is healthy: the appliance was stopped for 19 s (port 25 refused connections meanwhile; senders retry) |
| up-migrated | | | PASS | | 21:10:37 admin: [2m2026-12-30T21:10:34.547624Z[0m [32m INFO[0m the state was migrated to the schema of this release [3mfrom[0m[2m=[0m1 [3mto[0m[2m=[0m2 [3msa |
| up-schema-2 | | | PASS | | schema_version = 2 |
| up-safety-copy | | | PASS | | /c/migration-safety/schema-1-2026-12-30T21-10-34Z/settings.toml: schema_version = 1 |
| up-kept-keys-settings-mail-volumes | | | PASS | | the signing keys, the settings (but the schema), mail.toml and the volume list are unchanged |
| up-seed-kept | | | PASS | | run seed: accepted 23, refused attempts 0, refusal window 0.0 s, copies in the mailbox 23, missing 0, duplicated 0, unexpected 0 |
| up-old-images-kept | | | PASS | | kept: every image of release 0.1.0 is still on the host |
| up-tag | | | PASS | | CONTINGENCY_TAG=0.2.0 |
| between1-received | | | PASS | | run between1: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| newer-schema-refused | 1 | 1 | PASS | 2s | [2m2026-12-30T21:12:10.306816Z[0m [31mERROR[0m the state cannot be used [3merror[0m[2m=[0msettings.toml has schema version 2, newer than this release knows (1): i |
| newer-schema-unchanged | | | PASS | | schema_version = 2 |
| rb-keep-mail | 0 | 0 | PASS | 39s | 21:12:52 ROLLED BACK to release 0.1.0 and verified in 39 s |
| rb-keep-mail-schema-1 | | | PASS | | schema_version = 1 |
| rb-keep-mail-up1 | | | PASS | | run up1: accepted 100, refused attempts 13, refusal window 13.3 s, copies in the mailbox 100, missing 0, duplicated 0, unexpected 0 |
| rb-keep-mail-between1 | | | PASS | | run between1: accepted 22, refused attempts 0, refusal window 0.0 s, copies in the mailbox 22, missing 0, duplicated 0, unexpected 0 |
| rb-keep-mail-state | | | PASS | | the keys, settings, mail.toml and volumes are those of before the upgrade |
| up2-0.2.0 | 0 | 0 | PASS | 55s | 21:14:08 UPGRADED from release 0.1.0 to release 0.2.0 and verified |
| between2-received | | | PASS | | run between2: accepted 23, refused attempts 0, refusal window 0.0 s, copies in the mailbox 23, missing 0, duplicated 0, unexpected 0 |
| rb-full | 0 | 0 | PASS | 41s | 21:15:27 ROLLED BACK to release 0.1.0 and verified in 39 s |
| rb-full-between2-lost | | | PASS | | run between2: accepted 23, refused attempts 0, refusal window 0.0 s, copies in the mailbox 0, missing 23, duplicated 0, unexpected 0 |
| rb-full-traffic-during | | | PASS | | run rb2: accepted 82, refused attempts 23, refusal window 23.4 s, copies in the mailbox 50, missing 32, duplicated 0, unexpected 0 |
| rb-full-up1-kept | | | PASS | | run up1: accepted 100, refused attempts 13, refusal window 13.3 s, copies in the mailbox 100, missing 0, duplicated 0, unexpected 0 |
| up-fail-0.2.90 | 1 | 1 | PASS | 131s | 21:18:29 FAILED: the services of release 0.2.90 do not start; not healthy: mta (unhealthy), webmail (created) |
| rb-after-0.2.90 | 0 | 0 | PASS | 44s | 21:19:12 ROLLED BACK to release 0.1.0 and verified in 43 s |
| up-fail-0.2.91 | 1 | 1 | PASS | 162s | 21:21:53 FAILED: admin of release 0.2.91 is not healthy after 120s (its log is in the report; a state migration that failed says so there) |
| up-fail-0.2.91-reason | | | PASS | | admin-1 \| [2m2026-12-30T21:19:55.676880Z[0m [31mERROR[0m the state cannot be used [3merror[0m[2m=[0mcannot migrate the state from schema version 1 to 2: the test  |
| up-fail-0.2.91-state-untouched | | | PASS | | schema_version = 1 |
| rb-after-0.2.91 | 0 | 0 | PASS | 40s | 21:22:36 ROLLED BACK to release 0.1.0 and verified in 40 s |
| up-fail-0.2.92 | 1 | 1 | PASS | 59s | 21:23:35 FAILED: the verification of release 0.2.92 failed (above) |
| up-fail-0.2.92-reason | | | PASS | | FAIL audit: webmail: 80/tcp is published at 127.0.0.1:8081127.0.0.1:8099, the settings say 127.0.0.1:8081 |
| rb-after-0.2.92 | 0 | 0 | PASS | 47s | 21:24:28 ROLLED BACK to release 0.1.0 and verified in 48 s |
| failures-up1-kept | | | PASS | | run up1: accepted 100, refused attempts 13, refusal window 13.3 s, copies in the mailbox 100, missing 0, duplicated 0, unexpected 0 |
| upgrade-then-rb-postfix-differs | 3 | 3 | PASS | 84s | REFUSED: Postfix differs between release 0.2.0 and release 0.1.0 (or the running release's manifest cannot be found): the queue cannot be kept; give --replace-queue to re |
| rb-after-postfix-case | 0 | 0 | PASS | 45s | 21:26:47 ROLLED BACK to release 0.1.0 and verified in 46 s |
| minor-to-0.2.0 | 0 | 0 | PASS | 3699s | 22:28:25 UPGRADED from release 0.1.0 to release 0.2.0 and verified |
| minor-0.3.0 | 0 | 0 | PASS | 69s | 22:29:35 UPGRADED from release 0.2.0 to release 0.3.0 and verified |
| minor-only-webmail | | | PASS | | images changed: webmail  |
| minor-up1-kept | | | PASS | | run up1: accepted 100, refused attempts 13, refusal window 13.3 s, copies in the mailbox 100, missing 0, duplicated 0, unexpected 0 |
| minor-volumes-never-removed | | | PASS | | kept: the 5 volumes of the appliance, through every upgrade and rollback |
