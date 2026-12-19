#!/bin/sh
# Scenario 27 (ticket E2-06): UTF-8 content end-to-end signing: an authenticated submission
# whose body carries UTF-8 (accents, non-Latin script, emoji) is signed and verifies with both
# independent verifiers.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-06"
reset_state
docker compose -f "$COMPOSE_FILE" --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 27 (E2-06): UTF-8 body end-to-end signing"

python3 - "$TESTS_TMP/E2-27-utf8.eml" <<'PY'
import sys

msg = (
    "From: alice@client.test\r\n"
    "To: friend@outside.test\r\n"
    "Subject: E2-06 utf8 signed\r\n"
    "Date: Fri, 27 Nov 2026 10:00:00 +0000\r\n"
    "Message-ID: <scenario-E2-06-utf8@client.test>\r\n"
    "MIME-Version: 1.0\r\n"
    "Content-Type: text/plain; charset=UTF-8\r\n"
    "\r\n"
    "héllo wörld — 你好 🎉 dkim utf8\r\n"
)
open(sys.argv[1], "wb").write(msg.encode("utf-8"))
PY

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --raw "$TESTS_TMP/E2-27-utf8.eml" --from alice@client.test --to friend@outside.test --subject "E2-06 utf8 signed" --body "héllo wörld" --auth-user alice@client.test --auth-pass alice-pass

if wait_for_sink 1 90; then
    pass "27 (E2-06): UTF-8 signed message delivered to sink"
else
    fail "27 (E2-06): UTF-8 signed message did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-06/alice-utf8-signed.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-06/alice-utf8-signed.eml" >/dev/null 2>&1; then
    pass "27 (E2-06): UTF-8 signed message verifies (both verifiers PASS)"
else
    fail "27 (E2-06): UTF-8 signed message did not verify"
fi

reset_state
