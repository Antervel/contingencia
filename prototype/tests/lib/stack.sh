#!/bin/sh
# Shared stack helpers for the scenario suite (tickets E1-11, E1-13).
#
# The compose files under test are selected with COMPOSE_FILE, separated by ":".
# The default is the local prototype stack (compose.yaml); the CI test gate sets
# COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml so the suite
# drives exactly the release stack it started from the freshly built images.
# STACK_ENV_FILE names a settings file for them (install/test.env), when the
# values are not already in the environment.
#
# All compose commands used by the suite go through $COMPOSE, so the stack the
# suite inspects is always the stack it started.

STACK_LIB_DIR="${TESTS_LIB_DIR:-$(cd "$(dirname "$0")" && pwd)}"
STACK_REPO_ROOT=$(cd "$STACK_LIB_DIR/../../.." && pwd)

COMPOSE_FILE="${COMPOSE_FILE:-compose.yaml}"
COMPOSE="docker compose"
STACK_OLD_IFS=$IFS
IFS=:
for stack_file in $COMPOSE_FILE; do
    case "$stack_file" in
        /*|?:/*) ;;
        *) stack_file="$STACK_REPO_ROOT/$stack_file" ;;
    esac
    COMPOSE="$COMPOSE -f $stack_file"
done
IFS=$STACK_OLD_IFS
if [ -n "${STACK_ENV_FILE:-}" ]; then
    case "$STACK_ENV_FILE" in
        /*|?:/*) ;;
        *) STACK_ENV_FILE="$STACK_REPO_ROOT/$STACK_ENV_FILE" ;;
    esac
    COMPOSE="$COMPOSE --env-file $STACK_ENV_FILE"
fi
# The compose tool ignores COMPOSE_FILE when -f is given, so the list stays
# available to the scenarios, which source this file again.

# Scratch files of the scenarios (git-ignored), inside the repository so the
# same path works for the host tools and for docker cp on every host.
TESTS_TMP="$STACK_REPO_ROOT/prototype/tests/output/tmp"
mkdir -p "$TESTS_TMP"

ensure_services() {
    # Bring every service back to the running state. Scenarios stop `main` or
    # `mta` on purpose, and a failed assertion exits before the scenario can
    # restore them; without this, one failure cascades into every later
    # scenario that needs the stopped service.
    $COMPOSE start >/dev/null 2>&1 || true

    # Wait until the sink API answers: the next scenario may send mail at once.
    i=0
    while [ "$i" -lt 30 ]; do
        if sh "$STACK_LIB_DIR/sink.sh" count >/dev/null 2>&1; then
            return 0
        fi
        sleep 1
        i=$((i + 1))
    done
    return 1
}
