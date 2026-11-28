#!/bin/sh
# Scenario 24 (ticket E2-08): failure behavior - signer down, slow, restarted (D8).
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

mkdir -p "$REPO_ROOT/docs/evidence/E2-08"
reset_state
docker compose -f "$COMPOSE_FILE" --profile test up -d dns verify >/dev/null 2>&1 || true

echo "--- 24 (E2-08): signer down -> submission fails cleanly, nothing sent unsigned"

$COMPOSE --profile test stop dkim >/dev/null 2>&1 || true

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from alice@client.test --to friend@outside.test --subject "E2-08 signer down" --body "hello signer down" --auth-user alice@client.test --auth-pass alice-pass

if wait_for_sink 1 60; then
    fail "24 (E2-08): signer down but message delivered to sink (DANGEROUS: unsigned mail sent)"
else
    pass "24 (E2-08): signer down -> submission did not deliver to sink (tempfail/deferred)"
fi

echo "--- 24 (E2-08): port 25 unaffected while signer is down"

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:2525 --from alice@client.test --to friend@outside.test --subject "E2-08 port25 while dkim down" --body "hello port25 while dkim down"

if wait_for_sink 1 60; then
    pass "24 (E2-08): port 25 relay unaffected by signer outage (delivered, unsigned)"
else
    fail "24 (E2-08): port 25 relay failed while signer down"
fi

echo "--- 24 (E2-08): signer restarted -> submission signs again"

# Part 2 delivered one unsigned message to the sink; clear it so part 3's
# delivery is the single expected message in the sink again.
sh "$SCRIPT_DIR/sink.sh" clear >/dev/null 2>&1

$COMPOSE --profile test start dkim >/dev/null 2>&1 || true
i=0
while [ "$i" -lt 30 ]; do
    if docker compose -f "$COMPOSE_FILE" --profile test ps --format json dkim 2>/dev/null | grep -q '"Health":"healthy"'; then
        break
    fi
    sleep 2
    i=$((i + 1))
done

python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from alice@client.test --to friend@outside.test --subject "E2-08 signer back" --body "hello signer back" --auth-user alice@client.test --auth-pass alice-pass

if wait_for_sink 1 90; then
    pass "24 (E2-08): after dkim restart, submission signed and delivered"
else
    fail "24 (E2-08): after dkim restart, submission did not deliver"
fi

sh "$SCRIPT_DIR/sink.sh" raw 1 > "$REPO_ROOT/docs/evidence/E2-08/alice-signer-restarted.eml"

if sh "$SCRIPT_DIR/dkim.sh" verify "$REPO_ROOT/docs/evidence/E2-08/alice-signer-restarted.eml" >/dev/null 2>&1; then
    pass "24 (E2-08): after restart, signed message verifies (both verifiers PASS)"
else
    fail "24 (E2-08): after restart, signed message did not verify"
fi

reset_state
