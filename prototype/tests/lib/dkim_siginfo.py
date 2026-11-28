#!/usr/bin/env python3
"""DKIM signature tag printer for the prototype harness (ticket E2-04).

Reads a raw RFC5322 message (bytes, CRLF preserved) and prints the tags of the
DKIM-Signature header(s) in readable form.

Usage: python3 dkim_siginfo.py <file>
Prints: d=, s=, a=, c=, h= (and any other tags found).

Header values may be folded across multiple lines (continuation lines start
with space/tab); they are unfolded before parsing tags.
"""

import sys


def unfold(head: str):
    """Unfold a header block into a list of (name, value) tuples."""
    headers = []
    current_name = None
    current_value = []
    for line in head.split("\r\n"):
        if line[:1] in (" ", "\t") and current_name is not None:
            # Continuation line of the previous header.
            current_value.append(line.strip())
        else:
            if current_name is not None:
                headers.append((current_name, " ".join(current_value)))
            name, _, value = line.partition(":")
            current_name = name.strip()
            current_value = [value.strip()]
    if current_name is not None:
        headers.append((current_name, " ".join(current_value)))
    return headers


def parse(message: bytes):
    text = message.decode("utf-8", "replace")
    head = text.split("\r\n\r\n", 1)[0]
    sigs = []
    for name, value in unfold(head):
        if name.lower() != "dkim-signature":
            continue
        tags = {}
        for part in value.split(";"):
            part = part.strip()
            if "=" in part:
                k, _, v = part.partition("=")
                tags[k.strip().lower()] = v.strip()
        sigs.append((name, tags))
    return sigs


def main() -> int:
    if len(sys.argv) < 2:
        print("usage: dkim_siginfo.py <file>", file=sys.stderr)
        return 2
    with open(sys.argv[1], "rb") as f:
        message = f.read()
    sigs = parse(message)
    if not sigs:
        print("no DKIM-Signature header found")
        return 1
    for name, tags in sigs:
        print(f"DKIM-Signature:")
        for k, v in sorted(tags.items()):
            print(f"  {k}={v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
