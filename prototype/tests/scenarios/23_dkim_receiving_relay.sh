#!/bin/sh
# Scenario 23 (ticket E2-07): receiving and relaying stay unsigned and unaffected (D6).
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-07"
reset_state
docker compose -f "$COMPOSE_FILE" --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 23 (E2-07): port 25 plain relay -> no signature added by us"

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:2525 --from alice@client.test --to friend@outside.test --subject "E2-07 port25 plain" --body "hello port25"

if wait_for_sink 1 90; then
    pass "23 (E2-07): port25 plain message delivered to sink"
else
    fail "23 (E2-07): port25 plain message did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-07/port25-plain.eml"

if grep -q "^DKIM-Signature:" "$REPO_ROOT/docs/evidence/E2-07/port25-plain.eml"; then
    fail "23 (E2-07): milter added a signature on the port 25 relay path"
else
    pass "23 (E2-07): no DKIM-Signature added on port 25 relay"
fi

echo "--- 23 (E2-07): port 25 relay of sender-signed message -> signature verifies after relay"

printf 'From: alice@client.test\r\nTo: friend@outside.test\r\nSubject: E2-07 sender-signed\r\nDate: Fri, 27 Nov 2026 09:00:00 +0000\r\nMessage-ID: <scenario-E2-07-sender-signed@client.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\nhello sender-signed\r\n' > /tmp/opencode/E2-07-plain.eml

E2_07_VERIFY_CID=$(docker compose -f "$COMPOSE_FILE" --profile test ps -q verify)
docker cp /tmp/opencode/E2-07-plain.eml "$E2_07_VERIFY_CID":/tmp/E2-07-plain.eml
docker compose -f "$COMPOSE_FILE" --profile test exec -T verify python3 /verify/sign_msg.py /tmp/E2-07-plain.eml /tmp/E2-07-signed-by-sender.eml --domain client.test --selector backup --key /keys/client.test/client.test.key
docker cp "$E2_07_VERIFY_CID":/tmp/E2-07-signed-by-sender.eml /tmp/opencode/E2-07-signed-by-sender.eml

sh "$SCRIPT_DIR/sink.sh" clear >/dev/null 2>&1

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:2525 --raw /tmp/opencode/E2-07-signed-by-sender.eml --from alice@client.test --to friend@outside.test

if wait_for_sink 1 90; then
    pass "23 (E2-07): sender-signed message delivered to sink via port 25"
else
    fail "23 (E2-07): sender-signed message did not deliver via port 25"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-07/port25-signed-by-sender.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-07/port25-signed-by-sender.eml" >/dev/null 2>&1; then
    pass "23 (E2-07): sender signature survives port 25 relay (both verifiers PASS)"
else
    fail "23 (E2-07): sender signature did not survive port 25 relay"
fi

echo "--- 23 (E2-07): authenticated submission -> signed; BCC personal copy carries the signature"

sh "$SCRIPT_DIR/sink.sh" clear >/dev/null 2>&1

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from carol@other.test --to alice@client.test --subject "E2-07 bcc copy" --body "hello bcc" --auth-user carol@other.test --auth-pass carol-pass

if wait_for_sink 1 90; then
    pass "23 (E2-07): BCC-submission message delivered to sink"
else
    fail "23 (E2-07): BCC-submission message did not deliver"
fi

if imap_wait_ready alice@client.test alice-pass 1 90; then
    pass "23 (E2-07): BCC copy delivered to alice INBOX"
else
    fail "23 (E2-07): BCC copy not delivered to alice INBOX"
fi

if python3 "$SCRIPT_DIR/imap_raw.py" --user alice@client.test --password alice-pass --action fetch > "$REPO_ROOT/docs/evidence/E2-07/alice-bcc-copy.eml"; then
    pass "23 (E2-07): BCC copy fetched from alice INBOX"
else
    fail "23 (E2-07): BCC copy not found in alice INBOX"
fi

if grep -q "^DKIM-Signature:" "$REPO_ROOT/docs/evidence/E2-07/alice-bcc-copy.eml"; then
    pass "23 (E2-07): BCC copy carries the DKIM signature"
else
    fail "23 (E2-07): BCC copy does not carry the DKIM signature"
fi

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-07/alice-bcc-copy.eml" >/dev/null 2>&1; then
    pass "23 (E2-07): BCC copy signature verifies (both verifiers PASS)"
else
    fail "23 (E2-07): BCC copy signature did not verify"
fi

echo "--- 23 (E2-07): port 25 relay to internal address -> BCC copy must stay unsigned"

reset_state

sh "$SCRIPT_DIR/sink.sh" clear >/dev/null 2>&1

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:2525 --from alice@client.test --to alice@client.test --subject "E2-07 bcc port25" --body "hello bcc port25"

if wait_for_sink 1 90; then
    pass "23 (E2-07): port25 BCC-submission message delivered to sink"
else
    fail "23 (E2-07): port25 BCC-submission message did not deliver"
fi

if imap_wait_ready alice@client.test alice-pass 1 90; then
    pass "23 (E2-07): port25 BCC copy delivered to alice INBOX"
else
    fail "23 (E2-07): port25 BCC copy not delivered to alice INBOX"
fi

if python3 "$SCRIPT_DIR/imap_raw.py" --user alice@client.test --password alice-pass --action fetch > "$REPO_ROOT/docs/evidence/E2-07/alice-bcc-port25.eml"; then
    pass "23 (E2-07): port25 BCC copy fetched from alice INBOX"
else
    fail "23 (E2-07): port25 BCC copy not found in alice INBOX"
fi

if grep -q "^DKIM-Signature:" "$REPO_ROOT/docs/evidence/E2-07/alice-bcc-port25.eml"; then
    fail "23 (E2-07): BCC copy of relayed mail carries a signature"
else
    pass "23 (E2-07): BCC copy of port25-relayed mail has no signature (no signing on relay path)"
fi

reset_state
