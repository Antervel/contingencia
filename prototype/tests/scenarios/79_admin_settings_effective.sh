#!/bin/sh
# Scenario 79 (ticket E4-15, E4-11): a settings change through the interface is
# effective in the live mail server (postconf), then restored.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

admin_reset_password
[ "$(admin_login)" = "303" ] || fail "79 (E4-15): login failed"

# Save the settings page with a queue lifetime and a rate limit, keeping the
# other values shown on the page.
save_settings() {
    admin_get /settings >/dev/null
    version=$(sed -n 's/.*name="state_version" value="\([0-9a-f]*\)".*/\1/p' "$ADMIN_PAGE" | head -n 1)
    host=$(sed -n 's/.*name="public_hostname" type="text" value="\([^"]*\)".*/\1/p' "$ADMIN_PAGE" | head -n 1)
    main=$(sed -n 's/.*name="main" type="text" value="\([^"]*\)".*/\1/p' "$ADMIN_PAGE" | head -n 1)
    admin_form /settings "state_version=$version" "public_hostname=$host" "main=$main" \
        "queue_lifetime_days=$1" recipient_policy=any "submission_rate_limit=$2" >/dev/null
}

save_settings 50 2
live=$($COMPOSE exec -T mta postconf -h maximal_queue_lifetime | tr -d '\r')
rate=$($COMPOSE exec -T mta postconf -P submission/inet/smtpd_client_message_rate_limit | tr -d '\r')
if [ "$live" = "50d" ]; then
    pass "79 (E4-15): queue lifetime effective (50d)"
else
    fail "79 (E4-15): queue lifetime is $live"
fi
case "$rate" in
    *"= 2") pass "79 (E4-15): rate limit effective (2)" ;;
    *) fail "79 (E4-15): rate limit is $rate" ;;
esac

save_settings 100 1
live=$($COMPOSE exec -T mta postconf -h maximal_queue_lifetime | tr -d '\r')
if [ "$live" = "100d" ]; then
    pass "79 (E4-15): restored (100d)"
else
    fail "79 (E4-15): not restored ($live)"
fi
