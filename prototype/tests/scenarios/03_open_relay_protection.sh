#!/bin/sh
# Scenario 03 (ticket E1-04): open-relay protection: unauthenticated client may not relay
# to a domain that is not a relay domain.
#
# The probe arrives from outside the trusted networks (the published port), so the
# refusal must come at the SMTP conversation: the recipient is refused and nothing is
# queued. (Before Epic 4 the probe was accepted, because the trusted networks covered the
# Docker gateway, and only failed to arrive for lack of DNS; this scenario passed anyway.)
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

reset_state
if send_msg sender@sender.test intruder@evil.test "E1-11 open relay" "should not relay" >/dev/null 2>&1; then
    fail "03 (E1-04): unauthenticated relay to a non-relay domain was accepted"
else
    pass "03 (E1-04): unauthenticated relay to a non-relay domain refused at SMTP"
fi

c=$(queue_pending_count)
if [ "$c" = "0" ]; then
    pass "03 (E1-04): nothing queued for the relay probe"
else
    fail "03 (E1-04): the relay probe was queued ($c)"
fi

# Mail for a client domain from the same outside sender is still accepted: the relay
# domains (not the trusted networks) let it in.
if send_msg sender@sender.test alice@client.test "E1-11 relay domain" "client domain" >/dev/null 2>&1; then
    pass "03 (E1-04): mail for a relay domain accepted from an outside sender"
else
    fail "03 (E1-04): mail for a relay domain refused from an outside sender"
fi

reset_state
