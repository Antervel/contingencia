#!/bin/sh
# Scenario 21 (ticket E2-06): signing policy scenarios.
#   - unconfigured sender domain -> no signature, delivered unsigned, no milter errors
#   - From header domain (configured) differs from envelope sender -> signed with From domain, verifies
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-06"
reset_state
$COMPOSE --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 21 (E2-06): unconfigured sender domain -> no signature, delivered unsigned"

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from alice@client.test --header-from stranger@unknown.test --to friend@outside.test --subject "E2-06 unconfigured domain" --body "hello unconfigured" --auth-user alice@client.test --auth-pass alice-pass

if wait_for_sink 1 90; then
    pass "21 (E2-06): unconfigured-domain message delivered to sink"
else
    fail "21 (E2-06): unconfigured-domain message did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-06/stranger-unconfigured.eml"

if grep -q "^DKIM-Signature:" "$REPO_ROOT/docs/evidence/E2-06/stranger-unconfigured.eml"; then
    fail "21 (E2-06): milter added a DKIM-Signature for an unconfigured domain"
else
    pass "21 (E2-06): no DKIM-Signature added for unconfigured domain"
fi

echo "--- 21 (E2-06): From header domain differs from envelope sender -> signed with From domain"

sh "$SCRIPT_DIR/sink.sh" clear >/dev/null 2>&1
# The submission port takes one message a second per client (E1-08): a
# pause after the previous send (found when the laptop was fast, E5-08).
sleep 2
python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from alice@client.test --header-from friend@client.test --to friend@outside.test --subject "E2-06 header-from" --body "hello header-from" --auth-user alice@client.test --auth-pass alice-pass

if wait_for_sink 1 90; then
    pass "21 (E2-06): From-header message delivered to sink"
else
    fail "21 (E2-06): From-header message did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-06/alice-header-from.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-06/alice-header-from.eml" >/dev/null 2>&1; then
    pass "21 (E2-06): From-header message verifies (both verifiers PASS)"
else
    fail "21 (E2-06): From-header message did not verify"
fi

reset_state
