#!/usr/bin/env python3
"""DKIM signature counter for the prototype harness (ticket E2-04).

Usage: python3 dkim_count.py <file>
Prints the number of DKIM-Signature headers found in the message.
"""

import sys


def main() -> int:
    if len(sys.argv) < 2:
        print("usage: dkim_count.py <file>", file=sys.stderr)
        return 2
    with open(sys.argv[1], "rb") as f:
        message = f.read()
    text = message.decode("utf-8", "replace")
    head = text.split("\r\n\r\n", 1)[0]
    lines = head.split("\r\n")
    n = 0
    for l in lines:
        if l.lower().startswith("dkim-signature:"):
            n += 1
    print(n)
    return 0


if __name__ == "__main__":
    sys.exit(main())
