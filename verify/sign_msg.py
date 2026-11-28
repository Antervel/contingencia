#!/usr/bin/env python3
"""Test-only DKIM signing helper (Epic 2, ticket E2-04).

Signs a raw RFC5322 message with the dkimpy library (the same library the signer
uses, but here invoked directly on a saved message - no milter involved) and
writes the signed message to an output file.

Usage: python3 /verify/sign_msg.py <in> <out> --domain <domain> --selector <sel> --key <pem>
"""

import argparse
import sys

import dkim


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("infile")
    ap.add_argument("outfile")
    ap.add_argument("--domain", required=True)
    ap.add_argument("--selector", required=True)
    ap.add_argument("--key", required=True)
    ap.add_argument("--identity", default="alice@client.test")
    args = ap.parse_args()

    with open(args.infile, "rb") as f:
        message = f.read()
    with open(args.key, "rb") as f:
        privkey = f.read()

    signed = dkim.sign(
        message,
        selector=args.selector.encode(),
        domain=args.domain.encode(),
        privkey=privkey,
        identity=args.identity.encode(),
        canonicalize=(b"relaxed", b"simple"),
    )
    # dkim.sign returns only the DKIM-Signature header field; reassemble the
    # full message: original headers, the new DKIM-Signature, blank line, body.
    head, sep, body = message.partition(b"\r\n\r\n")
    signed_msg = head + b"\r\n" + signed.rstrip(b"\r\n") + b"\r\n\r\n" + body
    with open(args.outfile, "wb") as f:
        f.write(signed_msg)
    return 0


if __name__ == "__main__":
    sys.exit(main())
