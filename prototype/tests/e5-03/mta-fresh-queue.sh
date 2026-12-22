#!/bin/sh
# Ticket E5-03, step 1 (follow-up): the mta capabilities that the start on an
# EXISTING queue does not use are needed on a NEW installation, whose queue
# volume is empty (Postfix's start check creates the queue folders and sets
# their owners and modes). For each set given, the queue volume of the TEST
# stack is deleted, mta is started with that capability set, and the same
# functional check as cap-minimum.sh runs.
#
#   COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml STACK_ENV_FILE=install/test.env \
#   PROJECT=contingencia-release sh prototype/tests/e5-03/mta-fresh-queue.sh "CHOWN,SETGID,..." ...
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
: "${PROJECT:?set PROJECT}"
case "$PROJECT" in *release*|*test*|*ci*) ;; *) echo "refusing: $PROJECT does not look like a test project" >&2; exit 2 ;; esac
OVR="$TESTS_TMP/mta-fresh-override.yaml"
for set in "$@"; do
    $COMPOSE rm -sf mta >/dev/null 2>&1
    docker volume rm "${PROJECT}_queue" >/dev/null || { echo "could not delete the queue volume"; exit 1; }
    printf 'services:\n  mta:\n    cap_add: !override [%s]\n' "$set" > "$OVR"
    $COMPOSE -f "$OVR" up -d --no-deps mta >/dev/null 2>&1
    i=0
    while [ "$i" -lt 90 ]; do
        [ "$(docker inspect --format '{{.State.Health.Status}}' "$PROJECT-mta-1" 2>/dev/null)" = healthy ] && break
        sleep 2; i=$((i + 2))
    done
    if [ "$i" -ge 90 ]; then
        why=$(docker logs --tail 40 "$PROJECT-mta-1" 2>&1 | grep -i "denied\|not permitted\|fatal" | tail -n 1 | cut -c1-200)
        echo "FAILS  [$set] on an empty queue: never healthy (${why:-no message})"
        continue
    fi
    reset_state >/dev/null 2>&1
    send_msg sender@sender.test alice@client.test "E5-03 fresh queue" "check" >/dev/null 2>&1
    if ! wait_for_sink 1 40; then echo "FAILS  [$set] on an empty queue: the message did not reach main"; continue; fi
    $COMPOSE exec -T mta postqueue -p >/dev/null 2>&1 || { echo "FAILS  [$set]: postqueue -p"; continue; }
    $COMPOSE -f "$OVR" restart mta >/dev/null 2>&1; sleep 20
    [ "$(docker inspect --format '{{.State.Health.Status}}' "$PROJECT-mta-1")" = healthy ] || { echo "FAILS  [$set]: not healthy after a restart"; continue; }
    echo "WORKS  [$set] on an empty queue, and after a restart"
done
$COMPOSE rm -sf mta >/dev/null 2>&1
docker volume rm "${PROJECT}_queue" >/dev/null 2>&1
$COMPOSE up -d --no-deps --wait mta >/dev/null 2>&1
echo "restored: mta $(docker inspect --format '{{.State.Health.Status}}' "$PROJECT-mta-1")"
