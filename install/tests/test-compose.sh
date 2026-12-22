#!/bin/sh
# Ticket E5-02: static check of the production definition, rendered with the
# example settings (what an installation looks like). The test overlay must be
# refused by the same check (it proves the check sees what it looks for).
#   sh install/tests/test-compose.sh
cd "$(dirname "$0")/../.." || exit 1
PYTHON=${PYTHON:-python3}
fail=0

echo "--- production definition"
if docker compose --env-file install/.env.example -f compose.release.yaml config --format json \
    | "$PYTHON" install/tests/check_compose.py; then
    echo "PASS: the production definition"
else
    echo "FAIL: the production definition"
    fail=1
fi

echo "--- with the test overlay (must be refused)"
if docker compose --env-file install/.env.example -f compose.release.yaml -f compose.test-overlay.yaml \
    config --format json | "$PYTHON" install/tests/check_compose.py >/dev/null; then
    echo "FAIL: the test overlay passed the production check"
    fail=1
else
    echo "PASS: the test overlay is refused"
fi
exit $fail
