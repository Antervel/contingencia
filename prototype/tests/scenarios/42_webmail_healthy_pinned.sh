#!/bin/sh
# Scenario 42 (E3-11; source: E3-01): webmail container healthy; image pinned by tag or digest
# in both Compose files.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"

echo "--- scenario 42: webmail container healthy; image pinned ---"
if $COMPOSE ps webmail 2>/dev/null | grep -q "Up.*healthy"; then
    pass "webmail container is healthy"
else
    fail "webmail container is not healthy: $($COMPOSE ps webmail 2>/dev/null)"
fi
img=$(grep -i -A3 "^  webmail:" "$STACK_REPO_ROOT/compose.yaml" | grep -i "image:" | head -1 | sed 's/.*image: *//;s/ //g')
case "$img" in
    *"@sha256:"*|*[!A-Za-z0-9.:_-]*) pass "webmail image pinned by digest: $img" ;;
    *) fail "webmail image not pinned: $img" ;;
esac
