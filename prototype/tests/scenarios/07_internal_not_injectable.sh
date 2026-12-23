#!/bin/sh
# Scenario 07 (tickets E1-05, E1-12, E5-04): the internal mailbox domain is not
# injectable from outside: a message addressed to an internal delivery name is
# refused on port 25 and delivered neither as a personal copy nor to main.
# Until E5-04 this scenario applied the block itself; the shipped settings now
# carry it (main.cf smtpd_recipient_restrictions, written by mta/start).
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

reset_state

status=0
if send_msg sender@sender.test "alice^client.test@copies.invalid" "E1-11 internal inject" "hello internal" >/dev/null 2>&1; then
    fail "07 (E5-04): port 25 accepted a message for the internal domain"
    status=1
else
    pass "07 (E5-04): port 25 refuses the internal domain as a recipient"
fi
if imap_wait_ready alice@client.test alice-pass 0 15; then
    pass "07 (E1-05): internal address not delivered into personal mailbox"
else
    fail "07 (E1-05): internal address delivered into personal mailbox"
    status=1
fi
if wait_for_sink 0 20; then
    pass "07 (E1-05): internal address not relayed either"
else
    fail "07 (E1-05): internal address relayed"
    status=1
fi

reset_state
exit "$status"
