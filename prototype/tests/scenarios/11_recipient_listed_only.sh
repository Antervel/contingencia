#!/bin/sh
# Scenario 11 (ticket E1-06): "listed mailboxes only" policy (PRD FR-3): a recipient of a
# relay domain that is neither a listed mailbox nor in a catch-all domain is refused.
#
# The policy is the content of the generated relay_recipients table (Epic 4: `<address> OK`
# per listed mailbox, `@<domain> OK` per catch-all domain; the accept-any policy is
# `@<domain> OK` for every domain). The scenario writes the listed-only table for the
# fixtures through the admin container, reloads, probes, and puts the live table back.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

TABLE=/data/config/generated/postfix/relay_recipients

reset_state
$COMPOSE exec -T admin cp "$TABLE" /tmp/relay_recipients.bak >/dev/null 2>&1
# client.test has a catch-all; outside.test has no mailbox and no catch-all.
$COMPOSE exec -T admin sh -c "printf '@client.test OK\ncarol@other.test OK\n' > $TABLE" >/dev/null 2>&1
$COMPOSE exec -T mta postfix reload >/dev/null 2>&1
sleep 5

refused=0
send_msg sender@sender.test friend@outside.test "E1-11 listed only" "hello listed only" >/dev/null 2>&1 || refused=1
listed=0
send_msg sender@sender.test carol@other.test "E1-11 listed only (listed)" "hello listed" >/dev/null 2>&1 && listed=1

$COMPOSE exec -T admin cp /tmp/relay_recipients.bak "$TABLE" >/dev/null 2>&1
$COMPOSE exec -T mta postfix reload >/dev/null 2>&1
sleep 5

if [ "$refused" = "1" ]; then
    pass "11 (E1-06): listed-only: unlisted relay recipient refused"
else
    fail "11 (E1-06): listed-only: unlisted relay recipient accepted"
fi
if [ "$listed" = "1" ]; then
    pass "11 (E1-06): listed-only: listed mailbox accepted"
else
    fail "11 (E1-06): listed-only: listed mailbox refused"
fi
reset_state
