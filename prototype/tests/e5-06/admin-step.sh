#!/bin/sh
# admin-step.sh (ticket E5-06, test only): one change through the admin
# interface of the stack named by COMPOSE_FILE and STACK_ENV_FILE (as the
# scenario suite), with the suite's helpers; prints the result text.
#
#   admin-step.sh add-mailbox DOMAIN LOCAL PASSWORD
#   admin-step.sh delete-mailbox DOMAIN LOCAL
#   admin-step.sh add-domain DOMAIN
#   admin-step.sh delete-domain DOMAIN
#   admin-step.sh reapply
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
# shellcheck source=prototype/tests/lib/stack.sh
. "$TESTS_LIB_DIR/stack.sh"
# shellcheck source=prototype/tests/lib/admin.sh
. "$TESTS_LIB_DIR/admin.sh"
# ADMIN_STEP_NO_RESET=1: keep the current password (it was set by an earlier
# step); setting it writes the state, which a full-disk test must not need.
[ -n "${ADMIN_STEP_NO_RESET:-}" ] || admin_reset_password
[ "$(admin_login)" = 303 ] || { echo "Error: login failed"; exit 1; }
case "$1" in
    add-mailbox)
        admin_form /mailboxes/add "domain=$2" "local_part=$3" "password=$4" "password2=$4" >/dev/null
        admin_confirm ;;
    delete-mailbox)
        admin_form /mailboxes/delete "domain=$2" "local_part=$3" confirm=on >/dev/null
        admin_result ;;
    add-domain)
        admin_form /domains/new "name=$2" >/dev/null
        admin_confirm ;;
    delete-domain)
        admin_form /domains/delete "name=$2" "typed=$2" >/dev/null
        admin_result ;;
    reapply)
        admin_form /status/reapply >/dev/null
        sed -n 's/.*\(Re-applied[^<]*\).*/\1/p; s/.*\(The re-apply did not[^<]*\).*/\1/p' "$ADMIN_PAGE" | head -n 1 ;;
    *) echo "unknown step $1" >&2; exit 64 ;;
esac
