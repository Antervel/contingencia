#!/bin/sh
# Scenario 72 (ticket E4-15, E4-13): add a mailbox through the interface: it
# logs in, a message on port 25 lands in its INBOX, and it sends signed mail.
# Scenarios 75 and 76 continue with it (password change, deletion).
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

USER=scen72
PASS=scen72-password-1
reset_state
admin_reset_password
[ "$(admin_login)" = "303" ] || fail "72 (E4-15): login failed"
admin_form /mailboxes/add domain=client.test "local_part=$USER" "password=$PASS" "password2=$PASS" >/dev/null
result=$(admin_confirm)
case "$result" in
    Done:*"verified 1 of 1 changed passwords by login"*) pass "72 (E4-15): mailbox added, login verified" ;;
    *) fail "72 (E4-15): add mailbox: $result" ;;
esac

if [ "$(imap_count "$USER@client.test" "$PASS")" = "0" ]; then
    pass "72 (E4-15): the new mailbox logs in over IMAP"
else
    fail "72 (E4-15): the new mailbox does not log in"
fi
send_msg sender@sender.test "$USER@client.test" "E4-15 72 copy" "copy" >/dev/null 2>&1
if imap_wait_ready "$USER@client.test" "$PASS" 1 60; then
    pass "72 (E4-15): the copy landed in its INBOX"
else
    fail "72 (E4-15): no copy in its INBOX"
fi
sh "$SCRIPT_DIR/sink.sh" clear >/dev/null 2>&1
python3 "$SCRIPT_DIR/smtp_send.py" --server 127.0.0.1:5587 --from "$USER@client.test" --to friend@outside.test \
    --subject "E4-15 72 send" --body "signed" --auth-user "$USER@client.test" --auth-pass "$PASS" >/dev/null 2>&1
if wait_for_sink 1 60 && sh "$SCRIPT_DIR/sink.sh" raw 1 | grep -q "d=client.test"; then
    pass "72 (E4-15): it sends, signed for client.test"
else
    fail "72 (E4-15): its sent mail is missing or unsigned"
fi
