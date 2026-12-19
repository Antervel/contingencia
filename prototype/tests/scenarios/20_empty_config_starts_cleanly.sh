#!/bin/sh
# Scenario 20 (ticket E1-10): empty configuration: all generated tables zero bytes, Postfix
# starts and runs cleanly (empty tables accepted); user file may be empty too.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

# The generated tables live in the shared config volume (mounted read-only at /config in
# mta, read-write at /data/config in admin, technical.md section 6), so they are edited
# through the admin container, as the user that owns them.
POSTFIX_TABLES="relay_domains transport virtual_mailboxes recipient_bcc relay_recipients sender_login"
GENERATED=/data/config/generated

# Keep the live tables to put back afterwards.
for f in $POSTFIX_TABLES; do
    $COMPOSE exec -T admin cp "$GENERATED/postfix/$f" "/tmp/$f.bak" >/dev/null 2>&1
done

# Empty the generated tables.
for f in $POSTFIX_TABLES; do
    $COMPOSE exec -T admin sh -c ": > $GENERATED/postfix/$f" >/dev/null 2>&1
done

check1=0
$COMPOSE exec -T mta postfix check >/dev/null 2>&1 && check1=1

$COMPOSE restart mta >/dev/null 2>&1
sleep 12
check2=0
$COMPOSE exec -T mta postfix status >/dev/null 2>&1 && check2=1

# Restore the live tables.
for f in $POSTFIX_TABLES; do
    $COMPOSE exec -T admin cp "/tmp/$f.bak" "$GENERATED/postfix/$f" >/dev/null 2>&1
done
# Use a full container restart, not reload: master reload is currently crash-prone in
# this environment (master segfault on reload); a container restart is the operational
# equivalent for picking up configuration changes.
$COMPOSE restart mta >/dev/null 2>&1

if [ "$check1" = "1" ]; then
    pass "20 (E1-10): postfix check passes with empty tables"
else
    fail "20 (E1-10): postfix check failed with empty tables"
fi
if [ "$check2" = "1" ]; then
    pass "20 (E1-10): postfix starts cleanly with empty tables"
else
    fail "20 (E1-10): postfix did not start cleanly with empty tables"
fi

reset_state
