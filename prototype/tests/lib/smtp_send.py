#!/usr/bin/env python3
"""Send a raw SMTP message (like swaks) to the prototype mta for scenario tests.

Usage:
  smtp_send.py --from SENDER --to RECIPIENT [--subject S] [--body B] [--server HOST:PORT]

Used by prototype/tests scenarios (ticket E1-11). Replaces the swaks CLI for
environments where swaks is not installed.
"""
import argparse
import os
import smtplib
import ssl
from email.mime.base import MIMEBase
from email.mime.multipart import MIMEMultipart
from email.mime.text import MIMEText
from email.policy import SMTP as EMAIL_SMTP_POLICY
from email.utils import formatdate


def build_multipart(from_hdr: str, to: str, subject: str, body: str, body_ctype: str, attach_path: str, attach_name: str, attach_type: str) -> bytes:
    """Build a multipart/mixed message: text body + one attachment (used by the DKIM
    large-attachment scenario, ticket E2-06/E2-12)."""
    msg = MIMEMultipart("mixed")
    msg.attach(MIMEText(body, _subtype=body_ctype.split(";")[0].split("/")[1], _charset="utf-8"))
    part = MIMEBase(*attach_type.split("/"))
    with open(attach_path, "rb") as f:
        part.set_payload(f.read())
    part.add_header("Content-Disposition", "attachment", filename=attach_name)
    part.add_header("Content-Type", attach_type)
    msg.attach(part)
    msg["From"] = from_hdr
    msg["To"] = to
    msg["Subject"] = subject
    msg["Date"] = formatdate(usegmt=True)
    msg["Message-ID"] = f"<scenario-attach-{formatdate(usegmt=True).replace(' ', '-')}@{from_hdr.split('@')[1]}>"
    msg["MIME-Version"] = "1.0"
    return msg.as_bytes(policy=EMAIL_SMTP_POLICY)


def main() -> int:
    p = argparse.ArgumentParser(description="SMTP test sender for prototype scenarios")
    p.add_argument("--server", default="127.0.0.1:2525", help="SMTP host:port (default mta published port)")
    p.add_argument("--from", dest="sender", required=True, help="Envelope sender")
    p.add_argument("--to", required=True, help="Recipient (single address)")
    p.add_argument("--subject", default="scenario test")
    p.add_argument("--body", default="hello scenario")
    p.add_argument("--message-id", default=None, help="Optional explicit Message-ID")
    p.add_argument("--auth-user", default=None, help="SMTP AUTH login (e.g. user@domain)")
    p.add_argument("--auth-pass", default=None, help="SMTP AUTH password")
    p.add_argument("--auth-type", default="plain", choices=["plain", "login", "cram-md5"])
    p.add_argument("--header-from", default=None, help="From header value (defaults to --from; allows From != envelope sender)")
    p.add_argument("--body-type", default="text", choices=["text", "html"], help="Body Content-Type (text or html)")
    p.add_argument("--raw", default=None, help="Send raw message from file instead of building from fields")
    p.add_argument("--attach", default=None, help="Path to attachment file (MIME multipart)")
    p.add_argument("--attach-name", default=None, help="Attachment filename (default: basename of path)")
    p.add_argument("--attach-type", default="application/octet-stream", help="Attachment MIME type")
    args = p.parse_args()

    host, port_str = args.server.rsplit(":", 1)
    port = int(port_str)

    if args.raw:
        msg = open(args.raw, "rb").read()
    else:
        from_hdr = args.header_from or args.sender
        body_ctype = "text/html" if args.body_type == "html" else "text/plain"
        if args.attach:
            msg = build_multipart(from_hdr, args.to, args.subject, args.body, body_ctype, args.attach, args.attach_name or os.path.basename(args.attach), args.attach_type)
        else:
            msg = (
                f"From: {from_hdr}\r\n"
                f"To: {args.to}\r\n"
                f"Subject: {args.subject}\r\n"
                f"Date: {formatdate(usegmt=True)}\r\n"
                f"Message-ID: <{args.message_id or 'scenario-' + formatdate(usegmt=True).replace(' ', '-')}@{from_hdr.split('@')[1]}>\r\n"
                f"MIME-Version: 1.0\r\n"
                f"Content-Type: {body_ctype}; charset=UTF-8\r\n"
                "\r\n"
                f"{args.body}\r\n"
            )

    with smtplib.SMTP(host, port, timeout=30) as s:
        s.ehlo("sender.test")
        if args.auth_user is not None:
            s.login(args.auth_user, args.auth_pass)
        s.sendmail(args.sender, [args.to], msg)
        s.quit()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
