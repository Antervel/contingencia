#!/bin/sh
# Scenario 93 (ticket E4-15, E4-10): every protected page needs a session, a
# state change needs the token, the security headers are present, and wrong
# logins are slowed.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
. "$TESTS_LIB_DIR/admin.sh"

status=0
for path in / /domains "/mailboxes?domain=client.test" /settings /status /result; do
    code=$(curl -s -o /dev/null -w '%{http_code}' "$ADMIN_URL$path")
    if [ "$code" != "303" ]; then
        fail "93 (E4-15): $path answered $code without a session"
        status=1
    fi
done
[ "$status" = "0" ] && pass "93 (E4-15): protected pages need a session"

admin_reset_password
[ "$(admin_login)" = "303" ] || fail "93 (E4-15): login failed"
code=$(curl -s -o /dev/null -w '%{http_code}' -b "$ADMIN_JAR" -d "csrf=forged" "$ADMIN_URL/logout")
if [ "$code" = "403" ]; then
    pass "93 (E4-15): a forged token is refused"
else
    fail "93 (E4-15): a forged token answered $code"
fi

headers=$(curl -s -D - -o /dev/null "$ADMIN_URL/login")
missing=""
for h in "content-security-policy: default-src" "x-frame-options: DENY" "x-content-type-options: nosniff" "cache-control: no-store"; do
    printf '%s' "$headers" | grep -qi "$h" || missing="$missing [$h]"
done
if [ -z "$missing" ]; then
    pass "93 (E4-15): security headers present"
else
    fail "93 (E4-15): headers missing:$missing"
fi

start=$(date +%s)
for i in 1 2 3 4 5 6; do
    curl -s -c "$TESTS_TMP/t.jar" -b "$TESTS_TMP/t.jar" -o "$ADMIN_PAGE" "$ADMIN_URL/login"
    t=$(admin_page_token)
    curl -s -c "$TESTS_TMP/t.jar" -b "$TESTS_TMP/t.jar" -o /dev/null --data-urlencode "csrf=$t" \
        --data-urlencode "password=wrong-password-$i" "$ADMIN_URL/login"
done
elapsed=$(( $(date +%s) - start ))
if [ "$elapsed" -ge 2 ]; then
    pass "93 (E4-15): wrong logins are slowed (${elapsed}s for 6)"
else
    fail "93 (E4-15): no slowdown (${elapsed}s for 6)"
fi
