#!/bin/sh
# shellcheck disable=SC2015 # pass always succeeds and fail exits, so "a && pass || fail" is safe
# Ticket E5-03: the hardened webmail works end to end (log in, send a message
# that reaches main, read the mailbox list). The suite's scenarios do not log
# in to the webmail, so this is the check that the read-only root file
# system, the dropped capabilities and the new start script keep it working.
#   WEB=http://127.0.0.1:8081 COMPOSE_FILE=... STACK_ENV_FILE=... sh prototype/tests/e5-03/webmail-smoke.sh
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
WEB="${WEB:-http://127.0.0.1:8081}"
. "$TESTS_LIB_DIR/webmail.sh"

reset_state
web_login alice@client.test alice-pass > "$TESTS_TMP/webmail-login.txt"
out=$(cat "$TESTS_TMP/webmail-login.txt")
echo "$out"
[ -n "$TOKEN" ] && pass "webmail: alice logged in (token received)" || fail "webmail: login failed ($out)"
web_compose_id
[ -n "$CID" ] && pass "webmail: compose opened" || fail "webmail: no compose session"
res=$(web_send alice@client.test friend@outside.test "E5-03 webmail smoke" "sent from the hardened webmail")
echo "$res"
if wait_for_sink 1 60; then
    pass "webmail: the message sent from the webmail reached main"
else
    fail "webmail: the message did not reach main"
fi
list=$(curl -sk -b "$JAR" -c "$JAR" "$WEB/?_task=mail&_action=list&_mbox=INBOX&_remote=1&_token=$TOKEN" -H "X-Roundcube-Request: $TOKEN" -o /dev/null -w '%{http_code}')
[ "$list" = "200" ] && pass "webmail: the mailbox list loads" || fail "webmail: the mailbox list answered $list"
