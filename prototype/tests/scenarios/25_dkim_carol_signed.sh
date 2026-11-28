#!/bin/sh
# Scenario 25 (ticket E2-05): authenticated submission by carol@other.test is signed
# with her own domain key (other.test, selector backup); both independent verifiers must PASS.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-05"
reset_state
docker compose -f "$COMPOSE_FILE" --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 25 (E2-05): carol@other.test submission signed with other.test key"

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from carol@other.test --to friend@outside.test --subject "E2-05 carol signed" --body "hello carol" --auth-user carol@other.test --auth-pass carol-pass

if wait_for_sink 1 90; then
    pass "25 (E2-05): carol submission delivered to sink"
else
    fail "25 (E2-05): carol submission did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-05/carol-signed.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-05/carol-signed.eml" >/dev/null 2>&1; then
    pass "25 (E2-05): carol-signed message verifies (both verifiers PASS)"
else
    fail "25 (E2-05): carol-signed message did not verify"
fi

if sh "$SCRIPT_DIR/dkim.sh" signature-info "$REPO_ROOT/docs/evidence/E2-05/carol-signed.eml" 2>/dev/null | grep -q "d=other.test"; then
    pass "25 (E2-05): carol signature uses d=other.test (other.test key, not the client.test key)"
else
    fail "25 (E2-05): carol signature did not use d=other.test"
fi

reset_state
