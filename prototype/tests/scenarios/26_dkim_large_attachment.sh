#!/bin/sh
# Scenario 26 (ticket E2-06): large attachment (~10MB) end-to-end signing: signed message
# must verify with both independent verifiers; exactly one signature.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-06"
reset_state
docker compose -f "$COMPOSE_FILE" --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 26 (E2-06): large attachment end-to-end signing"

# Postfix default message_size_limit (10240000 = 10MB) would refuse the ~10MB
# attachment; raise it for the duration of the scenario and restore afterwards.
# (main.cf lives in the mta image at /etc/postfix, so the value is set with
# postconf -e and Postfix is reloaded; both are container-local. A restart would
# apply the install-time limit again, CONTINGENCY_MESSAGE_SIZE_LIMIT, E5-01.)
$COMPOSE exec -T mta postconf -e "message_size_limit = 52428800" >/dev/null 2>&1
$COMPOSE exec -T mta postfix reload >/dev/null 2>&1 || true
ensure_mta

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from alice@client.test --to friend@outside.test --subject "E2-06 large attachment" --body "hello large attachment" --auth-user alice@client.test --auth-pass alice-pass --attach "$REPO_ROOT/prototype/tests/data/10mb.bin" --attach-name 10mb.bin

$COMPOSE exec -T mta postconf -e "message_size_limit = 10240000" >/dev/null 2>&1
$COMPOSE exec -T mta postfix reload >/dev/null 2>&1 || true

if wait_for_sink 1 120; then
    pass "26 (E2-06): large-attachment message delivered to sink"
else
    fail "26 (E2-06): large-attachment message did not deliver"
fi

$COMPOSE exec -T mta postconf -e "message_size_limit = 10240000" >/dev/null 2>&1
$COMPOSE exec -T mta postfix reload >/dev/null 2>&1 || true

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-06/alice-large-attached.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-06/alice-large-attached.eml" >/dev/null 2>&1; then
    pass "26 (E2-06): large-attachment signed message verifies (both verifiers PASS)"
else
    fail "26 (E2-06): large-attachment signed message did not verify"
fi

sig_count=$(sh "$SCRIPT_DIR/dkim.sh" count-signatures "$REPO_ROOT/docs/evidence/E2-06/alice-large-attached.eml")
if [ "$sig_count" = "1" ]; then
    pass "26 (E2-06): large-attachment message carries exactly one DKIM-Signature"
else
    fail "26 (E2-06): large-attachment message carries $sig_count DKIM-Signatures (expected 1)"
fi

reset_state
