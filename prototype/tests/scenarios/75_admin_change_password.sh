#!/bin/sh
# Scenario 75 (ticket E4-15, E4-13): change a password through the interface:
# the old password stops working, the new one works. Uses the mailbox of 72.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

USER=scen72
OLD=scen72-password-1
NEW=scen72-password-2
admin_reset_password
[ "$(admin_login)" = "303" ] || fail "75 (E4-15): login failed"
admin_form /mailboxes/password domain=client.test "local_part=$USER" "password=$NEW" "password2=$NEW" >/dev/null
case "$(admin_confirm)" in
    Done:*"Applied and verified"*) pass "75 (E4-15): password changed and verified" ;;
    *) fail "75 (E4-15): password change failed" ;;
esac
if [ -n "$(imap_count "$USER@client.test" "$NEW" 2>/dev/null)" ]; then
    pass "75 (E4-15): the new password works"
else
    fail "75 (E4-15): the new password does not work"
fi
if [ -z "$(imap_count "$USER@client.test" "$OLD" 2>/dev/null)" ]; then
    pass "75 (E4-15): the old password stopped working"
else
    fail "75 (E4-15): the old password still works"
fi
