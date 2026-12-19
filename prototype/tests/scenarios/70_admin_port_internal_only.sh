#!/bin/sh
# Scenario 70 (ticket E4-15, E4-01): the admin interface is published only on
# the loopback interface of the host, never on all interfaces.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

binding=$($COMPOSE port admin 8080 2>/dev/null | head -n 1)
case "$binding" in
    127.0.0.1:*) pass "70 (E4-15): admin published on the loopback only ($binding)" ;;
    *) fail "70 (E4-15): admin published as '$binding'" ;;
esac
