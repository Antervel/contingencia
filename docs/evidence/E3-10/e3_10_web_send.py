#!/usr/bin/env python3
"""E3-10: send a message through the webmail (Roundcube HTTP API) with an attachment."""
import re
import uuid

import requests

BASE = "https://localhost:8443"
USER = "alice@client.test"
PASS = "alice-pass"
FROM = "alice@client.test"
TO = "friend@outside.test"
SUBJECT = "E3-10 size test"
MESSAGE = "hello from e3-10 size test"
ATTACH = "/tmp/opencode/near-limit.bin"

s = requests.Session()
s.verify = False

r = s.get(BASE + "/")
token = re.search(r'_token" value="([^"]+)"', r.text).group(1)
r = s.post(BASE + "/?_task=login&_token=%s&_action=login" % token,
           data={"_token": token, "_task": "login", "_action": "login", "_user": USER, "_pass": PASS})
r = s.get(BASE + "/?_task=mail&_token=%s" % token)
token = re.search(r'_token" value="([^"]+)"', r.text).group(1)
r = s.get(BASE + "/?_task=mail&_action=compose&_token=%s" % token)
m = re.search(r"_id=([0-9a-f]+)", r.url) or re.search(r"_id=([0-9a-f]+)", r.text)
cid = m.group(1)

r = s.post(BASE + "/?_task=mail&_action=send&_id=%s&_token=%s" % (cid, token),
           data={"_token": token, "_task": "mail", "_action": "send", "_id": cid,
                 "_from": FROM, "_to": TO, "_subject": SUBJECT, "_message": MESSAGE},
           files={"_attachments[]": ("e3-10-attach.bin", open(ATTACH, "rb").read(), "application/octet-stream")})
print("SEND_STATUS", r.status_code)
print("HAS_SUCCESS", "Message sent successfully" in r.text)
m = re.search(r"Error[^<]{0,300}", r.text)
print("ERR", m.group(0) if m else None)
print("TEXT", r.text[:600])
