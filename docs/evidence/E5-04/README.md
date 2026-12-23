# E5-04 evidence: mail TLS and port 25

Laptop (Docker Desktop), images `0.0.0-local`, 2026-12-23. The "outside host"
is the E5-04 test client (`prototype/tests/e5-04/client.Dockerfile`: swaks,
openssl, the Docker command line) on the host network, reaching port 25
through its published address (127.0.0.1:2525), as the internet does.
Settings and decisions: `docs/MAIL-TLS.md`; summary: `docs/FINDINGS-E5.md`,
section E5-04.

| File | What it shows | Made by |
|---|---|---|
| `matrix.md` | TLS protocol range, the compatibility matrix (16 legitimate cases), the protections, the open relay test, the SMTP smuggling sequences | `prototype/tests/e5-04/port25-matrix.sh` |
| `flood.md` | Connection floods limited, normal mail accepted right after | `prototype/tests/e5-04/flood.sh` |
| `renewal.md` | Certificate replaced under continuous TLS traffic and an open session; three invalid replacements refused; a short-lived certificate before and after expiry, with the expiry check | `prototype/tests/e5-04/renewal.sh` |
| `main-tls.md` | TLS on the relay to `main` for each `CONTINGENCY_MAIN_TLS` level, a private authority, an expired certificate at `main`, recovery | `prototype/tests/e5-04/main-tls.sh` |
| `audit.txt`, `audit-breaks.txt` | The E5-03 hardening audit with the new TLS folder mount (production definition alone) | `install/audit-hardening.sh`, `install/tests/test-audit.sh` |
| `suite.txt` | The whole scenario suite on the final configuration (production definition + test overlay) | `prototype/tests/run-all.sh` |
| `suite-rerun-08.txt` | Scenario 08 alone, five times (its one failure in `suite.txt` was an LMTP connection drop) | `run-all.sh --only 08` |

All certificates in these files come from throwaway test authorities. The
SHA-256 fingerprints are of those test certificates.
