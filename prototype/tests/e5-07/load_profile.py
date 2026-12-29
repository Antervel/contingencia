#!/usr/bin/env python3
"""load_profile.py (ticket E5-07, test only): send a mail load profile to the
appliance's port 25 and record the result of every message.

The profile (agreed with the owner, runs shortened to 15 minutes): a normal
rate in messages per hour, a peak of FACTOR times that rate for PEAK seconds
starting at PEAK_AT, messages of SIZE KB on average, and ATTACH_PCT % of them
with an attachment of ATTACH_MB MB. Each message goes to one recipient drawn
from the recipients file (one address per line), from sender@sender.test.

  python3 load_profile.py --server 127.0.0.1:2525 --recipients users.txt \
      --duration 900 --rate 1000 --peak-factor 10 --peak-at 300 --peak 300 \
      --size 100 --attach-pct 5 --attach-mb 2 --out sent.txt

Each of 8 senders keeps its connection for up to 10 messages: the appliance
allows 60 connections a minute from one client (ticket E5-04), and real mail
comes from many servers; one address sending one message per connection would
test that limit, not the appliance.

The output file has one line per message: the time it was sent (seconds since
the start), its size in bytes, and the SMTP reply code (or "error"). The last
line is a summary. The message bodies are random words (mail is not
compressed on the volumes, so their size is what is stored).
"""
import argparse
import base64
import os
import random
import smtplib
import threading
import time
from email.message import EmailMessage

WORDS = ("relay queue copy mailbox domain signature archive invoice meeting "
         "report budget schedule project review contract delivery customer "
         "account support request update notice reminder summary").split()


def body_text(rng, size):
    words = []
    n = 0
    while n < size:
        w = rng.choice(WORDS)
        words.append(w)
        n += len(w) + 1
    lines = [" ".join(words[i:i + 12]) for i in range(0, len(words), 12)]
    return "\n".join(lines) + "\n"


def make_message(rng, n, to, size_kb, attach_mb, with_attachment):
    msg = EmailMessage()
    msg["From"] = "sender@sender.test"
    msg["To"] = to
    msg["Subject"] = f"E5-07 load {n}"
    msg["Message-ID"] = f"<load-{n}-{os.getpid()}@sender.test>"
    # Sizes vary around the average: from half to one and a half times.
    size = int(size_kb * 1024 * rng.uniform(0.5, 1.5))
    msg.set_content(body_text(rng, size))
    if with_attachment:
        data = rng.randbytes(int(attach_mb * 1024 * 1024))
        msg.add_attachment(data, maintype="application", subtype="octet-stream",
                           filename=f"attachment-{n}.bin")
    return msg


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", default="127.0.0.1:2525")
    ap.add_argument("--recipients", required=True)
    ap.add_argument("--duration", type=int, default=900)
    ap.add_argument("--rate", type=float, default=1000, help="messages per hour")
    ap.add_argument("--peak-factor", type=float, default=10)
    ap.add_argument("--peak-at", type=int, default=300)
    ap.add_argument("--peak", type=int, default=300, help="peak length, seconds")
    ap.add_argument("--size", type=float, default=100, help="average size, KB")
    ap.add_argument("--attach-pct", type=float, default=5)
    ap.add_argument("--attach-mb", type=float, default=2)
    ap.add_argument("--count", type=int, default=0, help="send exactly N messages, as fast as allowed")
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()

    host, port = a.server.rsplit(":", 1)
    with open(a.recipients) as f:
        rcpts = [line.strip() for line in f if "@" in line]
    rng = random.Random(a.seed)

    # The send times.
    times = []
    t = 0.0
    if a.count:
        times = [0.0] * a.count
    else:
        while t < a.duration:
            times.append(t)
            peak = a.peak_at <= t < a.peak_at + a.peak
            t += 3600.0 / (a.rate * (a.peak_factor if peak else 1))
    plan = [(n, times[n], rng.choice(rcpts), rng.random() * 100 < a.attach_pct) for n in range(len(times))]

    lock = threading.Lock()
    results = []
    start = time.monotonic()
    workers = 8
    per_connection = 10

    def worker(k):
        conn = None
        used = 0
        for n, at, to, att in plan[k::workers]:
            local = random.Random(a.seed * 100003 + n)
            raw = make_message(local, n, to, a.size, a.attach_mb, att).as_bytes()
            delay = at - (time.monotonic() - start)
            if delay > 0:
                time.sleep(delay)
            sent_at = time.monotonic() - start
            code = "error"
            try:
                if conn is None or used >= per_connection:
                    if conn is not None:
                        try:
                            conn.quit()
                        except Exception:
                            pass
                    conn = smtplib.SMTP(host, int(port), timeout=60)
                    conn.ehlo("load.sender.test")
                    used = 0
                conn.sendmail("sender@sender.test", [to], raw)
                used += 1
                code = "250"
            except smtplib.SMTPResponseException as e:
                code = str(e.smtp_code)
                conn = None
            except smtplib.SMTPRecipientsRefused as e:
                code = str(list(e.recipients.values())[0][0])
            except Exception:
                code = "error"
                conn = None
            with lock:
                results.append((sent_at, len(raw), code, att))
        if conn is not None:
            try:
                conn.quit()
            except Exception:
                pass

    threads = [threading.Thread(target=worker, args=(k,)) for k in range(workers)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()

    results.sort()
    ok = sum(1 for r in results if r[2] == "250")
    with open(a.out, "w") as f:
        for at, size, code, att in results:
            f.write(f"{at:.1f} {size} {code} {'attachment' if att else 'plain'}\n")
        total = sum(r[1] for r in results)
        f.write(f"# sent {len(results)} ok {ok} failed {len(results) - ok} "
                f"bytes {total} attachments {sum(1 for r in results if r[3])} "
                f"seconds {time.monotonic() - start:.0f}\n")
    print(open(a.out).read().splitlines()[-1])


if __name__ == "__main__":
    main()
