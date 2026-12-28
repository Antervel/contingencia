#!/usr/bin/env python3
"""smtp_probe.py (ticket E5-06, test only): send one message and print the
server's reply at each step, so a test can see a temporary refusal (4xx), a
permanent one (5xx) or acceptance (250).

  smtp_probe.py HOST:PORT FROM TO [MESSAGE-ID]

Prints one line: "<step> <code> <text>" for the last step reached (connect,
mail, rcpt, data or accepted). Exit status 0 when the message was accepted.
"""
import smtplib
import sys


def main():
    host, port = sys.argv[1].rsplit(":", 1)
    sender, rcpt = sys.argv[2], sys.argv[3]
    mid = sys.argv[4] if len(sys.argv) > 4 else "probe@sender.test"
    body = (
        "From: %s\r\nTo: %s\r\nSubject: E5-06 probe\r\nMessage-ID: <%s>\r\n\r\nprobe\r\n"
        % (sender, rcpt, mid)
    )
    try:
        s = smtplib.SMTP(host, int(port), timeout=60)
    except OSError as e:
        print("connect - %s" % e)
        return 1
    try:
        s.ehlo("probe.sender.test")
        code, text = s.mail(sender)
        if code != 250:
            print("mail %d %s" % (code, text.decode(errors="replace")))
            return 1
        code, text = s.rcpt(rcpt)
        if code not in (250, 251):
            print("rcpt %d %s" % (code, text.decode(errors="replace")))
            return 1
        code, text = s.data(body.encode())
        if code != 250:
            print("data %d %s" % (code, text.decode(errors="replace")))
            return 1
        print("accepted %d %s" % (code, text.decode(errors="replace")))
        return 0
    except smtplib.SMTPServerDisconnected as e:
        print("disconnected - %s" % e)
        return 1
    finally:
        try:
            s.quit()
        except Exception:
            pass


if __name__ == "__main__":
    sys.exit(main())
