#!/bin/sh
# Scenario 22 (ticket E2-06): message-content scenarios.
#   - HTML body end-to-end: authenticated submission, HTML body -> signed -> verifies
#   - tamper with the delivered signed message -> both verifiers FAIL
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-06"
reset_state
docker compose -f "$COMPOSE_FILE" --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 22 (E2-06): HTML body end-to-end signing"

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from alice@client.test --to friend@outside.test --subject "E2-06 html body" --body "<html><body><p>hello html</p></body></html>" --body-type html --auth-user alice@client.test --auth-pass alice-pass

if wait_for_sink 1 90; then
    pass "22 (E2-06): HTML signed message delivered to sink"
else
    fail "22 (E2-06): HTML signed message did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-06/alice-html-signed.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-06/alice-html-signed.eml" >/dev/null 2>&1; then
    pass "22 (E2-06): HTML signed message verifies (both verifiers PASS)"
else
    fail "22 (E2-06): HTML signed message did not verify"
fi

echo "--- 22 (E2-06): tamper with delivered signed message -> both verifiers FAIL"

cp "$REPO_ROOT/docs/evidence/E2-06/alice-html-signed.eml" /tmp/opencode/E2-06-tampered.eml
python3 -c "
data = open('/tmp/opencode/E2-06-tampered.eml', 'rb').read()
tampered = data.replace(b'hello html', b'hello htmlx')
assert tampered != data, 'tamper target not found'
open('/tmp/opencode/E2-06-tampered.eml', 'wb').write(tampered)
"
if sh "$SCRIPT_DIR/dkim.sh" verify /tmp/opencode/E2-06-tampered.eml >/dev/null 2>&1; then
    fail "22 (E2-06): tampered message unexpectedly verified"
else
    pass "22 (E2-06): tampered message fails verification (both verifiers FAIL)"
fi

reset_state
