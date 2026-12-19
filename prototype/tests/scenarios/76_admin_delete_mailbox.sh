#!/bin/sh
# Scenario 76 (ticket E4-15, E4-13, E4-08): delete the mailbox of 72 (it holds
# mail): it is gone with its mail folder; a re-created mailbox of the same name
# starts empty.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

USER=scen72
PASS=scen72-password-3
admin_reset_password
[ "$(admin_login)" = "303" ] || fail "76 (E4-15): login failed"
admin_form /mailboxes/delete domain=client.test "local_part=$USER" confirm=on >/dev/null
case "$(admin_result)" in
    Done:*) pass "76 (E4-15): mailbox deleted" ;;
    *) fail "76 (E4-15): delete failed" ;;
esac
if $COMPOSE exec -T imap test -d "/var/mail/vhosts/client.test/$USER"; then
    fail "76 (E4-15): its mail folder is still there"
else
    pass "76 (E4-15): its mail folder is deleted"
fi
admin_form /mailboxes/add domain=client.test "local_part=$USER" "password=$PASS" "password2=$PASS" >/dev/null
admin_confirm >/dev/null
if [ "$(imap_count "$USER@client.test" "$PASS")" = "0" ]; then
    pass "76 (E4-15): the re-created mailbox starts empty"
else
    fail "76 (E4-15): the re-created mailbox is not empty"
fi
admin_form /mailboxes/delete domain=client.test "local_part=$USER" confirm=on >/dev/null
