#!/bin/sh
# Scenario 28 (tickets E2-05, E2-08): effective Postfix milter settings: the milter is wired
# on the submission service only (smtpd_milters=inet:dkim:8892, signing-only, tempfail) and
# there is no global milter in main.cf; port 25 carries none.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

reset_state

postconf_p=$(docker compose -f "$COMPOSE_FILE" exec -T mta postconf -P 2>/dev/null)

if echo "$postconf_p" | grep -q "^submission/inet/smtpd_milters = inet:dkim:8892"; then
    pass "28 (E2-05): effective settings: submission/inet/smtpd_milters = inet:dkim:8892"
else
    fail "28 (E2-05): effective settings: submission/inet/smtpd_milters = inet:dkim:8892 missing"
fi

if echo "$postconf_p" | grep -q "^submission/inet/milter_default_action = tempfail"; then
    pass "28 (E2-05): effective settings: submission/inet/milter_default_action = tempfail"
else
    fail "28 (E2-05): effective settings: submission/inet/milter_default_action = tempfail missing"
fi

if echo "$postconf_p" | grep -q "^submission/inet/milter_protocol = 6"; then
    pass "28 (E2-05): effective settings: submission/inet/milter_protocol = 6"
else
    fail "28 (E2-05): effective settings: submission/inet/milter_protocol = 6 missing"
fi

if echo "$postconf_p" | grep -q "^smtp/inet/smtpd_milters"; then
    fail "28 (E2-05): effective settings: port 25 (smtp/inet) has a milter (must not)"
else
    pass "28 (E2-05): effective settings: port 25 (smtp/inet) has no milter"
fi

if docker compose -f "$COMPOSE_FILE" exec -T mta postconf -n 2>/dev/null | grep -qi milter; then
    fail "28 (E2-05): effective settings: global milter setting present in main.cf (must not)"
else
    pass "28 (E2-05): effective settings: no global milter in main.cf"
fi

reset_state
