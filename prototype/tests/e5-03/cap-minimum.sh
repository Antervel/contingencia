#!/bin/sh
# Ticket E5-03, step 1: each kept capability is needed. For every container
# and every capability of its documented set, start the container WITHOUT
# that one capability and run a short functional check; a capability whose
# removal breaks nothing is reported (it must then be removed).
#
#   COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml STACK_ENV_FILE=install/test.env \
#   PROJECT=contingencia-release sh prototype/tests/e5-03/cap-minimum.sh [service ...]
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
: "${PROJECT:?set PROJECT}"
OVR="$TESTS_TMP/cap-override.yaml"

caps_of() {
    case "$1" in
        imap) echo "CHOWN DAC_OVERRIDE SETGID SETUID SYS_CHROOT" ;;
        dkim) echo "CHOWN DAC_READ_SEARCH SETGID SETUID" ;;
        mta) echo "CHOWN DAC_OVERRIDE FOWNER SETGID SETUID SYS_CHROOT" ;;
        webmail) echo "CHOWN SETGID SETUID" ;;
    esac
}

healthy_within() {
    i=0
    while [ "$i" -lt "$2" ]; do
        s=$(docker inspect --format '{{.State.Health.Status}}' "$PROJECT-$1-1" 2>/dev/null)
        [ "$s" = healthy ] && return 0
        sleep 2
        i=$((i + 2))
    done
    return 1
}

# A short check of what the container does; prints a reason on failure.
works() {
    case "$1" in
        mta)
            reset_state >/dev/null 2>&1
            send_msg sender@sender.test alice@client.test "E5-03 cap" "cap check" >/dev/null 2>&1 || { echo "port 25 refused the message"; return 1; }
            wait_for_sink 1 40 || { echo "the message did not reach main"; return 1; }
            $COMPOSE exec -T mta postqueue -p >/dev/null 2>&1 || { echo "postqueue -p failed"; return 1; }
            $COMPOSE exec -T mta postfix reload >/dev/null 2>&1 || { echo "postfix reload failed"; return 1; }
            $COMPOSE stop -t 30 mta >/dev/null 2>&1; code=$(docker inspect --format '{{.State.ExitCode}}' "$PROJECT-mta-1")
            $COMPOSE start mta >/dev/null 2>&1
            [ "$code" = 0 ] || { echo "stop exit code $code"; return 1; } ;;
        imap)
            imap_count alice@client.test alice-pass >/dev/null 2>&1 || { echo "IMAP login failed"; return 1; }
            $COMPOSE exec -T imap list-mailboxes >/dev/null 2>&1 || { echo "list-mailboxes failed"; return 1; }
            $COMPOSE exec -T imap doveadm user alice@client.test >/dev/null 2>&1 || { echo "doveadm user failed"; return 1; }
            reset_state >/dev/null 2>&1
            send_msg sender@sender.test alice@client.test "E5-03 cap imap" "cap check" >/dev/null 2>&1
            imap_wait_ready alice@client.test alice-pass 1 40 || { echo "local delivery (lmtp) failed"; return 1; }
            $COMPOSE stop -t 20 imap >/dev/null 2>&1; code=$(docker inspect --format '{{.State.ExitCode}}' "$PROJECT-imap-1")
            $COMPOSE start imap >/dev/null 2>&1
            [ "$code" = 0 ] || { echo "stop exit code $code"; return 1; } ;;
        dkim)
            $COMPOSE exec -T dkim dkim-list >/dev/null 2>&1 || { echo "dkim-list failed"; return 1; } ;;
        webmail)
            WEB=http://127.0.0.1:8081 sh "$(dirname "$0")/webmail-smoke.sh" >/dev/null 2>&1 || { echo "the webmail smoke test failed"; return 1; }
            $COMPOSE stop -t 10 webmail >/dev/null 2>&1; code=$(docker inspect --format '{{.State.ExitCode}}' "$PROJECT-webmail-1")
            $COMPOSE start webmail >/dev/null 2>&1
            [ "$code" = 0 ] || { echo "stop exit code $code"; return 1; } ;;
    esac
}

[ "$#" -gt 0 ] || set -- imap dkim mta webmail
for svc in "$@"; do
    all=$(caps_of "$svc")
    for cap in $all; do
        rest=$(echo "$all" | tr ' ' '\n' | grep -vx "$cap" | paste -sd, -)
        printf 'services:\n  %s:\n    cap_add: !override [%s]\n' "$svc" "$rest" > "$OVR"
        $COMPOSE -f "$OVR" up -d --no-deps --force-recreate "$svc" >/dev/null 2>&1
        if ! healthy_within "$svc" 90; then
            why=$(docker logs --tail 40 "$PROJECT-$svc-1" 2>&1 | grep -i "denied\|not permitted\|fatal\|error\|fail" | tail -n 1 | cut -c1-160)
            echo "NEEDED     $svc $cap: never healthy without it (${why:-no message})"
        elif why=$(works "$svc"); then
            echo "NOT NEEDED $svc $cap: healthy and working without it"
        else
            echo "NEEDED     $svc $cap: $why"
        fi
    done
    $COMPOSE up -d --no-deps --force-recreate "$svc" >/dev/null 2>&1
    healthy_within "$svc" 90 || echo "WARNING: $svc not healthy after the restore"
done
rm -f "$OVR"
