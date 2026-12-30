# Releases

How a release of the Contingency Mail Appliance is defined, made, checked and
delivered (ticket E5-09). The upgrade and the rollback: `docs/UPGRADE.md`.

## 1. What a release is

The pipeline (`.github/workflows/images.yml`) builds, tests and publishes the
four images on every push to `main`, under the full commit hash. A client
never runs "what was last pushed". A **release** is:

- a **selection** of images that were already built, tested and published for
  one commit. A release never rebuilds them;
- the upstream webmail image, pinned by digest;
- the installer kit, the documents and the release notes;
- **pinned by digest**. A tag can be moved; a digest cannot.

So a release is a promise that **these exact images were tested together**.

## 2. Version scheme

`MAJOR.MINOR.PATCH`, numbers only, compared number by number. The tag is
`vMAJOR.MINOR.PATCH`.

| Part | Raised when | The upgrade |
|---|---|---|
| MAJOR | a change needs a migration the upgrade cannot do alone, or a manual step (a setting to add, a DNS or firewall change) | the release notes give the steps; `upgrade_from_min` usually rises |
| MINOR | new behavior, a state schema change that migrates by itself, a changed component (for example a newer pinned webmail) | `upgrade.sh`, nothing else |
| PATCH | fixes only; no schema change, no data format change | `upgrade.sh`, nothing else |

`CONTINGENCY_TAG` in the settings file holds the installed release. It must
equal the kit's release. `upgrade.sh` and `rollback.sh` change it, and keep
the earlier file as `.env.before-<version>`. Backups record it, and
`restore.sh` checks it.

Each release states the oldest release it can be installed over:
`upgrade_from_min` in its manifest, from `release/UPGRADE-FROM`. An older
installation is refused, with the release to upgrade to first (a
skip-level upgrade).

## 3. The release manifest (`release-manifest.txt`)

A plain text file of `key=value` lines. It is the single description of the
release.

| Key | Value |
|---|---|
| `format` | `1` |
| `release`, `commit`, `date` | the version, the commit, the time it was made (UTC) |
| `platform` | `linux/amd64` (the images' platform; a multi-platform upstream index is reduced to this platform's image) |
| `image.admin`, `image.dkim`, `image.imap`, `image.mta` | `ghcr.io/antervel/contingencia/<name>@sha256:...`: our images, by digest |
| `image.webmail` | `docker.io/roundcube/roundcubemail@sha256:...`: the upstream image of this platform |
| `webmail_index` | the digest of the upstream multi-platform index that was pinned |
| `schema_version` | the state schema of the admin image (`admin schema-version`) |
| `upgrade_from_min` | the oldest release this one can be installed over |
| `upstream.postfix`, `upstream.dovecot`, `upstream.roundcube` | the upstream versions in the images. When Postfix or Dovecot changes, the mail or queue data format may change, and a rollback that keeps those volumes is refused |
| `hosts` | the supported hosts (`docs/SIZING.md`) |
| `signing` | `off`, or the method (section 6) |
| `sha256.<path>` | the checksum of every file of the kit |

## 4. The release files

`release/make-release.sh` makes them. The release workflow runs it, and so
can anyone (section 7).

| File | What |
|---|---|
| `contingency-X.Y.Z-kit.tar.gz` | the kit: `install/`, `compose.release.yaml` (every image by digest), `webmail/`, `docs/`, `RELEASE-NOTES.md`, `release-manifest.txt` |
| `contingency-X.Y.Z.bundle` and `.bundle.sha256` | the offline bundle: the kit and the images (section 8) |
| `release-manifest.txt` | as above |
| `contingency-X.Y.Z-sbom.tar.gz` | the bill of materials of each image and its vulnerability scan (`release/sbom-scan.sh`, E5-03) |
| `SHA256SUMS` | the checksums of every file above; `sha256sum -c SHA256SUMS` |

In the release's `compose.release.yaml` every image reads
`${CONTINGENCY_IMAGE_MIRROR:-ghcr.io}/antervel/contingencia/<name>@sha256:...`.
With the setting unset, the images come from their registries. With it set
(the offline bundle sets `127.0.0.1:47500`), they are found under that name.
The digest is the same either way.

## 5. The release process

1. The commit to release is on `main`, and its pipeline is **green**
   (`images.yml`: tests, scans, images published).
2. Write the release notes as `release/notes/X.Y.Z.md`, from
   `release/RELEASE-NOTES.template.md`. Fill in every section: what
   changed, what the installer and the administrator must do, any
   irreversible step (a schema migration; whether the mail and queue
   formats changed), the known issues, and the compatibility with the
   previous release. Raise `release/UPGRADE-FROM` if needed. Commit both.
3. Tag that commit and push the tag: `git tag vX.Y.Z <commit> && git push
   origin vX.Y.Z`.
4. The release workflow (`.github/workflows/release.yml`) runs. Each stage
   must pass, or nothing is published:
   - **gate**: the tag is `vX.Y.Z`; the release notes exist; the commit has
     a successful `images.yml` run on `main`; the four images exist for
     that commit. Nothing is built;
   - **test**: the release's `compose.release.yaml` (by digest) replaces the
     repository's. The stack must run exactly those digests. Then the full
     stage runs again: the scenario suite, the port 25 tests, and the
     hardening audit of the production definition;
   - **publish**: the release files (section 4), the signing hook
     (section 6), and a GitHub release with the files and the notes.
5. Check the published files: `sha256sum -c SHA256SUMS`, and read the
   manifest.

A release is never changed after it is published. A fix is a new PATCH
release.

## 6. Signing

**Signing is off.** The method is the owner's decision (an open decision of
E5-09). The hook is in place: set the repository variable `RELEASE_SIGNING`
to a name, and the publish job runs `release/sign-<name>.sh <release folder>`.
That script must write `SHA256SUMS.sig`, which is then published. For
example, cosign with keyless signing (also for the images, by digest) or a
GPG key held by the owner. Until then, the integrity rests on the checksums,
which are published with the release, and on the digests, which the engine
checks on every pull.

## 7. Making a release by hand (or for a test)

```
sh release/make-release.sh --version X.Y.Z --ref <commit hash> --out /tmp/release-X.Y.Z \
    --notes release/notes/X.Y.Z.md [--sbom]
```

It reads the digests from the registry (crane, pinned), the schema version
from the admin image, and the upstream versions from the images. It renders
the kit and its manifest, then makes the bundle and the checksums. The test
releases of E5-09 were made this way from a local registry
(`prototype/tests/e5-09/builder.sh`).

## 8. The offline bundle

For a host with no access to the registry (the sealed environment).

- **What it is:** one tar file, `contingency-X.Y.Z.bundle`. Inside, the
  folder `contingency-X.Y.Z/` holds the kit as released. Its `images/`
  folder holds a registry image (`registry-image.tar`, checked by
  fingerprint) and that registry's image store (`registry-storage.tar`),
  holding exactly the manifest's images. `SHA256SUMS` covers every file.
- **Why a registry store and not saved images:** `docker load` of a saved
  image loses its registry digest on a standard engine (overlay2), so a
  definition pinned by digest would not find it (E5-08 F4).
  `load-bundle.sh` serves the store on `127.0.0.1:47500` for a moment and
  pulls each image **by its digest**. The engine checks every digest, so a
  damaged or different image cannot load.
- **Made by** `install/bundle/make-bundle.sh` (from the manifest; each
  image's digest after the copy must equal the manifest's).
- **Loaded by** `install/bundle/load-bundle.sh`, also run by `install.sh
  --bundle` and `upgrade.sh --bundle`. It checks the checksums first (the
  bundle file's own, then every file), then loads, then checks each digest.
  It refuses a damaged bundle and a mismatched digest.
- **Size:** about 0.4 to 0.5 GB per release, measured in E5-09 (the images
  are already compressed; the file is not compressed again). It is not
  split. It fits on any USB key, and on any transfer that keeps a file
  whole (2 GB and more).
- **Transfer (the client's process):** copy the bundle file and its
  `.sha256` (or the release's `SHA256SUMS`) by the client's approved means.
  On the host: `sha256sum -c contingency-X.Y.Z.bundle.sha256`. The loader
  checks it again.

On the host:

```
tar -xf contingency-X.Y.Z.bundle -C /opt          # the kit: /opt/contingency-X.Y.Z
cd /opt/contingency-X.Y.Z
sh install/preflight.sh --env /etc/contingency/.env --no-outside --bundle .
sh install/install.sh   --env /etc/contingency/.env --no-outside --bundle .
sh install/verify-install.sh --env /etc/contingency/.env
```

(`install.sh --bundle` adds `CONTINGENCY_IMAGE_MIRROR=127.0.0.1:47500` to the
settings file. The `images/` folder can be deleted after the install.)
