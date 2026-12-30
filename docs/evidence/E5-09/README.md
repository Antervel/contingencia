# Evidence: E5-09 (release, offline bundle, upgrade and rollback)

Laptop, Docker Desktop 28.3.3, 2026-12-30. Two Docker-in-Docker containers
(Engine 28.3.3, Compose 2.39.2, Alpine):

- the **build host** stands in for the release pipeline: it publishes the
  test releases' images to a local registry (standing in for ghcr.io) and
  makes each release with `release/make-release.sh`, bundle included
  (`prototype/tests/e5-09/builder.sh`);
- the **test host** runs with `--network none` (no registry, no internet):
  each release reaches it only as its kit and its bundle. Driver:
  `prototype/tests/e5-09/releases.sh`; mail traffic:
  `prototype/tests/e5-09/traffic.sh` (one message about every half second to
  port 25, each with its own Message-ID, retried every second while refused,
  as a sending server does).

The test releases are described in `docs/FINDINGS-E5.md`, E5-09.

| File | What |
|---|---|
| `cases.md` | the final run: **62 of 62**, every case (wanted exit code, exit code, time, the line that matched) |
| `cases/*.txt` | the full output of each case. The generated administrator password and the password hashes are redacted |
| `cases-run3.md` | an earlier run: the full rollback refused by `restore.sh` (a non-empty queue), which led to the queue policy (finding F3) |
| `release-0.2.0/` | what a release looks like: its `release-manifest.txt`, `SHA256SUMS`, the bundle's `.sha256` and `BUNDLE.txt`, and its `compose.release.yaml` (every image by digest, with the mirror variable) |
| `gate-demo.txt` | the release workflow's test and publish stages on the build host: refused with a failing scenario (no release file), made without it |
| `sbom-0.1.0/` | `make-release.sh --sbom` on the build host: the scan summary of the five images and the release's `SHA256SUMS`, which lists every bill of materials and scan report (the files themselves, 20 MB, are not kept) |
| `suite-release.txt` | the full scenario suite on the laptop's release stack with the new admin image |

The counts of `up-traffic`, `between*`, `rb-*` and `minor-up1-kept` compare
the Message-IDs the sender saw accepted with the copies in the mailbox
(`doveadm fetch`), after a queue flush (finding F4: on the laptop a delivery
is deferred about every 30 s by a clock step of Docker Desktop's VM, and
waits in the queue for its retry).
