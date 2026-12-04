#!/bin/sh
# Tests for the delete-mailbox helper (Epic 4, ticket E4-05, step 4).
# The tests run the script directly, bypassing the service. The mail
# folder is overridden through HOME_BASE so the tests do not need
# root.

set -u

script="/home/lantech/contingencia/imap/helper/delete-mailbox"
work="$(mktemp -d)"
export HOME_BASE="$work"

fail=0

check_refuse() {
    desc="$1"
    shift
    if "$script" "$@" >/dev/null 2>&1; then
        echo "FAIL (should refuse): $desc"
        fail=1
    else
        echo "ok (refused): $desc"
    fi
}

# Refusals: wrong argument count, invalid domain, invalid local part.
check_refuse "no arguments"
check_refuse "one argument" "client.test"
check_refuse "invalid domain" "bad domain" "alice"
check_refuse "empty domain" "" "alice"
check_refuse "invalid local part" "client.test" "a/b"
check_refuse "invalid local part 2" "client.test" ""
check_refuse "invalid local part 3" "client.test" ".."

# The normal case: delete one directory, leave others.
mkdir -p "$work/client.test/alice" "$work/client.test/bob"
if "$script" client.test alice >/dev/null 2>&1; then
    echo "ok (deleted alice)"
else
    echo "FAIL: delete-mailbox client.test alice should succeed"
    fail=1
fi
if [ -d "$work/client.test/alice" ]; then
    echo "FAIL: alice directory still exists"
    fail=1
fi
if [ ! -d "$work/client.test/bob" ]; then
    echo "FAIL: bob directory was deleted"
    fail=1
else
    echo "ok (bob still exists)"
fi

rm -rf "$work"
if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "all delete-mailbox tests passed"
