#!/usr/bin/env python3
"""IMAP helper: fetch raw RFC822 of the last message in a mailbox (DKIM checks on copies).

Usage:
  imap_raw.py --user USER --password PASS --action fetch [--mailbox INBOX]

Prints the raw RFC822 bytes of the last message to stdout for piping into
verification helpers (e.g. prototype/tests/lib/dkim.sh verify).
"""

import argparse
import imaplib
import sys


def main() -> int:
    p = argparse.ArgumentParser(description="IMAP raw fetch helper")
    p.add_argument("--user", required=True)
    p.add_argument("--password", required=True)
    p.add_argument("--action", default="fetch")
    p.add_argument("--mailbox", default="INBOX")
    args = p.parse_args()

    m = imaplib.IMAP4("127.0.0.1", 1143, timeout=15)
    typ, data = m.login(args.user, args.password)
    if typ != "OK":
        raise RuntimeError(f"IMAP login failed for {args.user}: {data}")
    m.select(args.mailbox)
    typ, data = m.search(None, "ALL")
    if typ != "OK":
        raise RuntimeError(f"IMAP select failed: {data}")
    ids = data[0].split()
    raw = b""
    if ids:
        typ, msg_data = m.fetch(ids[-1], "(RFC822)")
        if typ == "OK":
            for item in msg_data:
                if isinstance(item, tuple):
                    raw = item[1]
    m.logout()
    # The exact bytes: a text-mode stream would change the line endings on
    # some hosts (Windows writes \r\n for \n), which breaks a DKIM signature.
    sys.stdout.buffer.write(raw)
    sys.stdout.buffer.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
