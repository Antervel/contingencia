# E5-03 evidence: container hardening

Laptop (Docker Desktop), images `0.0.0-local` built fresh (base pulled again,
no layer cache), 2026-12-22. Summary and reasoning: `docs/FINDINGS-E5.md`,
section E5-03; the rules: `docs/HARDENING.md`.

| File | What it shows |
|---|---|
| `cap-minimum.txt` | Each capability removed in turn (on existing volumes): which ones the container fails without, with the error |
| `mta-fresh-queue.txt` | The mta capabilities not used on an existing queue, tried on a new queue volume and with missing queue folders |
| `process-users.txt` | The user of every process, per container |
| `container-env-names.txt` | Variable names per container (no values) |
| `webmail-smoke.txt` | The hardened webmail: login, compose, send (reaches main), mailbox list |
| `suite.txt` | The whole scenario suite on the hardened production definition + test overlay |
| `audit.txt` | The audit on the production definition alone (no overlay) |
| `audit-breaks.txt` | The audit's deliberate breaks, each failing with the container and rule |
| `drills.txt` | The E5-02 restart, stop, queue, memory and log drills with the hardening applied |
| `health-breaks.md`, `health-breaks-rerun.md` | The E5-02 health-check breaks on the hardened stack; the rerun of the four the test could not apply at first |
| `sbom/summary.txt` | Scan counts per image (fresh build) |
| `sbom/summary-cached-build.txt` | The same images built from the layer cache, before the fresh build |
| `sbom/*.fixable*.txt` | The findings that have a fix, per image |

The SPDX bills of materials (about 20 MB) are not kept here: CI produces them
on every build as the `sbom-and-scan` artifact.
