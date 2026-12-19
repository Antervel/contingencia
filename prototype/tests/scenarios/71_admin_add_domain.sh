#!/bin/sh
# Scenario 71 (ticket E4-15, E4-12): add a domain through the interface: its key
# is created, its DNS record is shown, mail for it is relayed, with no manual
# step. The domain is removed again at the end.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

DOMAIN=scen71.test
reset_state
admin_reset_password
[ "$(admin_login)" = "303" ] || fail "71 (E4-15): login failed"

admin_form /domains/new "name=$DOMAIN" >/dev/null
admin_page_has "A signing key will be created" || fail "71 (E4-15): no confirmation page"
result=$(admin_confirm)
case "$result" in
    Done:*"Applied and verified"*) pass "71 (E4-15): domain added and verified" ;;
    *) fail "71 (E4-15): add domain: $result" ;;
esac

if $COMPOSE exec -T dkim test -s "/keys/$DOMAIN/$DOMAIN.key"; then
    pass "71 (E4-15): the signing key exists"
else
    fail "71 (E4-15): no signing key for $DOMAIN"
fi
admin_get "/domains/view?name=$DOMAIN" >/dev/null
if admin_page_has "_domainkey.$DOMAIN"; then
    pass "71 (E4-15): the DKIM record is shown"
else
    fail "71 (E4-15): no DKIM record on the domain page"
fi

send_msg sender@sender.test "anyone@$DOMAIN" "E4-15 71 relay" "relay" >/dev/null 2>&1
if wait_for_sink 1 60; then
    pass "71 (E4-15): mail for the new domain relayed to main"
else
    fail "71 (E4-15): mail for the new domain not relayed"
fi

admin_form /domains/delete "name=$DOMAIN" "typed=$DOMAIN" >/dev/null
case "$(admin_result)" in
    Done:*) pass "71 (E4-15): domain deleted again" ;;
    *) fail "71 (E4-15): delete failed" ;;
esac
if $COMPOSE exec -T dkim test -e "/keys/$DOMAIN"; then
    fail "71 (E4-15): the key folder is still there"
else
    pass "71 (E4-15): the key folder is gone"
fi
reset_state
