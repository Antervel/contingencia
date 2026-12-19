#!/bin/sh
# Scenario 85 (ticket E4-15, E4-09, E4-14): a hand-modified generated file is
# detected by "Check now", shown, and repaired by "Re-apply".
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

admin_reset_password
[ "$(admin_login)" = "303" ] || fail "85 (E4-15): login failed"
admin_form /status/reapply >/dev/null
$COMPOSE exec -T admin sh -c 'echo "# hand edit" >> /data/config/generated/postfix/transport'
admin_form /status/check >/dev/null
if admin_page_has "differs from the saved state"; then
    pass "85 (E4-15): drift detected and shown"
else
    fail "85 (E4-15): drift not shown"
fi
admin_form /status/reapply >/dev/null
admin_form /status/check >/dev/null
if admin_page_has "No drift found."; then
    pass "85 (E4-15): drift repaired by re-apply"
else
    fail "85 (E4-15): drift still there after re-apply"
fi
