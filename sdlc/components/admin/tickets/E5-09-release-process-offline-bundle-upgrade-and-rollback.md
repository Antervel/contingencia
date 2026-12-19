# E5-09: Release process, offline bundle, upgrade and rollback

**Epic:** E5 (Hardening and packaging)
**Size:** L
**Depends on:** E5-08
**Hypotheses covered:** P8, P9

## Context

So far the pipeline builds and publishes images on **every push to `main`** (PRD IR-8). A client cannot run "whatever was last pushed". It needs a **named release**: a known set of image versions that were tested together, with the files and documents to install it, in a form that also works in an environment **with no access to the registry** (the sealed environment, `technical.md` 12.7), and a safe way to move from one release to the next, and back.

A release is not a new build. It is a **selection and packaging** of images already built, tested and published from a specific commit, plus the installer kit and the documents, with checksums, so anyone can check that what they installed is what was released.

## What to do

### Part A: Releases

1. **Version scheme.** Define it (a simple, ordered scheme with a major part for changes needing a migration or a manual step, and minor and patch parts), recorded in `docs/RELEASE.md`. A release is a **tag** on a commit that has a **green pipeline** and whose images exist in the registry.
2. **Release manifest.** A plain text file listing: the release version, the commit, the date; each of our images with its **digest**; the **pinned upstream webmail image** with its digest; the state **schema version** and any migration included; the minimum supported previous release for an upgrade; the supported host versions; and the checksums of the release files. It is the single description of what the release is.
3. **Release workflow.** On a tag, a pipeline job (extending `.github/workflows/`, E5-14) that:
   - checks that the tagged commit has a **successful** pipeline run and that all five images exist by digest (it **does not rebuild**);
   - re-runs the **hardening audit** and the **scenario suite** against exactly those digests (the full stage), failing the release if anything fails;
   - creates the release files (below) and publishes them as the release's downloadable files, with a **checksum file**;
   - optionally **signs** the checksum file and the images (the method is the owner's decision; implement the chosen one, or leave the hook in place and document that signing is off).
4. **Release files:**
   - `compose.release.yaml` with all images pinned by **digest**;
   - the installer kit (`install/`) and the documents;
   - `release-manifest.txt` and `SHA256SUMS`;
   - the **bill of materials** of each image (E5-03) and the vulnerability scan report;
   - the **offline bundle** (Part B).
5. **Release notes** template and process: what changed, anything the installer or administrator must do, any irreversible step, the known issues, and the compatibility with the previous release.

### Part B: The offline bundle

6. Build `install/bundle/make-bundle.sh` that produces, from a release manifest, a single archive containing: the **images** (exported from the registry by digest, as saved image archives), the installer kit, the documents, the manifest and the checksums. Check, in the script, that each image's digest after export equals the manifest's.
7. Build `install/bundle/load-bundle.sh` (also run by `install.sh` when the bundle is present) that: verifies the checksums **first**, refuses a damaged bundle, loads the images into the host's runtime, verifies each loaded image's digest equals the manifest, and prints what it loaded. Run on a host with **no network access to the registry** (block it).
8. Record the **size** of the bundle and how it is transferred (the client's process). Decide whether to split large archives.
9. **Install from the bundle only:** on a clean host with the registry blocked and no internet at all, install the release using only the bundle and the documents, complete the first-run setup, and pass `verify-install.sh`. This is the P8 offline proof.

### Part C: Upgrade and rollback

10. **The upgrade procedure** (`docs/UPGRADE.md`), as numbered steps, written for the installer:
    1. read the release notes;
    2. run `preflight.sh` with the new release (it detects the existing installation and checks the upgrade is supported from the installed version);
    3. **take a backup** (`backup.sh`); the upgrade script **refuses to continue** without a backup newer than a short window (F9), unless explicitly overridden with a loud warning;
    4. load the new bundle or pull the new images;
    5. stop the stack in an orderly way, **keeping the volumes**;
    6. start the new release (the production order); `admin` runs its **state migration** if the schema version changed, and reconcile;
    7. run `verify-install.sh`;
    8. what to do on failure: **rollback** (below).
    Write `install/upgrade.sh` that does steps 2 to 7, with a dry-run, and prints a report. It never removes volumes.
11. **State schema migration.** If the epic's work or any later work changes the state files' schema version (E4-02), the service must **migrate** old files to the new version at start, **after taking its own safety copy**, and refuse files from a **newer** schema than it knows. Create a **test migration** (a trivial schema change in a test build, for example an added optional field) and prove the whole path: old files in, migration, new files out, and the old release still able to be restored from the safety copy. This is mainly a test of the mechanism; a real migration is written when a real change needs it.
12. **Rollback procedure.** Steps: stop; **restore the previous release's images** (kept on the host: the upgrade does not delete the old images until the installer says so); **restore the backup taken before the upgrade** (`restore.sh`), including the state files from before the migration; start; verify. Test it:
    - an upgrade that **fails** at each stage (new image fails its health check; migration fails; verification fails) and the rollback after it;
    - an upgrade that **succeeds** but is rolled back later by decision;
    - the loss of **any mail that arrived between the upgrade and the rollback**: record what happens to messages received on the new release (the queue and mail volumes were restored from the backup, so those arriving later are **lost from the appliance**, but queued originals that were already delivered to `main` are safe). Document this plainly in the procedure, with the advice to keep the window short, and the option of a **rollback that keeps the queue and mail volumes** when no data format changed (the release notes state whether that is safe).
13. **Upgrade under traffic.** Perform the upgrade while mail arrives continuously. Record the length of the **refusal window** (mail refused with a temporary error while `mta` restarts) and confirm **no message is lost or duplicated** (counts). Keep the window as short as the stop and start allows, and document the expected length.
14. **Upgrade of a single component** (for example only the webmail image to a newer pinned version, E3-09) as a **minor release**: the same procedure with fewer steps. Test it.
15. **Skip-level upgrade.** Test upgrading from release N to N+2 directly. If unsupported, the script **refuses with a clear message** naming the required intermediate release.

## Acceptance criteria

- **P9 PASS:** an upgrade from release N to N+1 (with a test migration included), done under mail traffic, completes with **data, keys, queue and settings preserved**, passes `verify-install.sh`, and the **rollback** returns to N with a verified working state. No message is lost or duplicated in either direction, except those documented in the rollback of mail received in between.
- **P8 (offline) PASS:** a clean host with no registry and no internet installs from the bundle and passes verification.
- The release workflow creates the release from a tag, **refuses** to release when a stage fails (demonstrate with a failing scenario), and produces the manifest, bundle, checksums, bill of materials and scan report.
- The bundle loader refuses a damaged bundle and a mismatched digest (test both).
- The upgrade script refuses without a recent backup, refuses an unsupported jump, and never removes volumes.
- A state file from a newer schema is refused with a clear message.
- The versioning scheme, the release process and the release notes template are written.
- Evidence in `docs/evidence/E5-09/`.

## How to test

```
git tag v0.1.0 && git push origin v0.1.0
gh run list --workflow release.yml --limit 3
sha256sum -c SHA256SUMS
install/bundle/make-bundle.sh --manifest release-manifest.txt --out contingency-0.1.0.bundle
# On the offline host
install/bundle/load-bundle.sh contingency-0.1.0.bundle
install/install.sh --env /etc/contingency/.env

# Upgrade under traffic
( while true; do swaks ...; sleep 0.5; done ) > /tmp/traffic.log &
install/upgrade.sh --env /etc/contingency/.env --to 0.2.0
# count accepted and delivered, check no duplicates by Message-ID

# Rollback
install/restore.sh --from /backups/pre-upgrade ; install/verify-install.sh
```

## Notes and pitfalls

- **A release is a promise that these exact images were tested together.** Never allow the release job to rebuild images, or the promise is empty.
- Pin by **digest**, always. A tag can be moved. The release definition uses digests, and the manifest records them.
- The old images must stay on the host until the installer removes them deliberately, or the rollback needs the network (or the old bundle) at the worst moment.
- An upgrade that changes a data format in the **mail** or **queue** volumes would make a rollback with those volumes unsafe. If the mail server or mailbox server version change touches the on-disk format, the release notes must say so (and the pinned upstream versions are checked at release time).
- A migration that runs **before** its safety copy is written is not safe. Test the order.

## Outputs

`docs/RELEASE.md`, the release workflow, the manifest format, `install/bundle/` scripts, `install/upgrade.sh`, `docs/UPGRADE.md`, evidence in `docs/evidence/E5-09/`, results for P8 (offline) and P9.
