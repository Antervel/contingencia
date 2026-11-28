#!/usr/bin/env python3
"""Test-only DKIM verifier harness (Epic 2, ticket E2-04).

Container-side helper: verifies a raw RFC5322 message with two independent
verifiers and prints one line per verifier.

  - Verifier 1: the dkimpy library (python3-dkim) - baseline (same author as the
    signer, so not fully independent).
  - Verifier 2: the OpenDKIM tools (opendkim-testmsg) - different implementation.

Usage: python3 /verify/verify_msg.py <file>
Exit status: 0 if both verifiers PASS, 1 if any FAIL or on error.

Note: the message is used as raw bytes; line endings are preserved (-C).
"""

import subprocess
import sys

import dkim

OPENDKIM_TESTMSG = "/usr/sbin/opendkim-testmsg"


def verify_dkimpy(message: bytes):
    """Verifier 1: dkimpy library verification (DNS lookup via resolver)."""
    ok = dkim.verify(message, dnsfunc=dkim.get_txt, minkey=1024, timeout=5)
    return {"verifier": "dkimpy", "ok": bool(ok)}


def verify_opendkim(message: bytes) -> dict:
    """Verifier 2: OpenDKIM tools (opendkim-testmsg). -C preserves CRLFs; the
    tool resolves the signing key through DNS (selector._domainkey.domain) and
    verifies the signature. rc=0 means valid, non-zero means invalid/missing.

    Reads the message from stdin (raw bytes) so callers may pipe any file
    without needing container-local paths.
    """
    proc = subprocess.run(
        [OPENDKIM_TESTMSG, "-C"],
        input=message,
        capture_output=True,
        timeout=60,
    )
    ok = proc.returncode == 0
    return {
        "verifier": "opendkim",
        "ok": ok,
        "returncode": proc.returncode,
        "stderr": proc.stderr.decode("utf-8", "replace").strip(),
    }


def main() -> int:
    if len(sys.argv) < 2:
        print("usage: verify_msg.py <file|->", file=sys.stderr)
        return 2
    if sys.argv[1] == "-":
        message = sys.stdin.buffer.read()
    else:
        with open(sys.argv[1], "rb") as f:
            message = f.read()

    r1 = verify_dkimpy(message)
    r2 = verify_opendkim(message)

    results = [r1, r2]
    all_ok = True
    for r in results:
        status = "PASS" if r["ok"] else "FAIL"
        if not r["ok"]:
            all_ok = False
        line = f"{r['verifier']}: {status}"
        if r["verifier"] == "opendkim":
            line += f" (rc={r['returncode']}) stderr={r['stderr']!r}"
        print(line)
    print("all_ok:", all_ok)
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
