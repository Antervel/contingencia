#!/bin/sh
# main-tls.sh (ticket E5-04, steps 3 and 4): TLS on the relay to main, for
# each value of CONTINGENCY_MAIN_TLS, with main's certificate from a private
# authority (main-ca.pem), and what happens when that certificate expires.
# Run from the repository root after renewal.sh (it reuses its test
# authority and TLS folder):
#
#   CONTINGENCY_TAG=0.0.0-local sh prototype/tests/e5-04/main-tls.sh > main-tls.md
#
# Recreates the test stack for each case and restores it on install/test.env
# at the end. Exit code = unexpected results.
set -u
out=prototype/tests/output/e5-04
certs=$out/certs
base="docker compose -f compose.release.yaml -f compose.test-overlay.yaml"
tlsmain="-f prototype/tests/e5-04/compose.main-tls.yaml"
src=$(pwd -W 2>/dev/null || pwd)
bad=0
check() { # what expected got
    m=PASS; [ "$2" = "$3" ] || { m=FAIL; bad=$((bad + 1)); }
    echo "- $m $1: expected $2, got $3"
}
in_client() {
    MSYS_NO_PATHCONV=1 docker run --rm --network host -v "$src:/src" contingency-e504-client "$@"
}
mta() { MSYS_NO_PATHCONV=1 docker exec contingencia-release-mta-1 "$@"; }
mailpit_count() {
    curl -s "http://127.0.0.1:8025/api/v1/search?query=subject:%22$1%22&limit=1" |
        sed -n 's/.*"messages_count":\([0-9]*\).*/\1/p'
}
queue_count() { mta postqueue -j 2>/dev/null | wc -l | tr -d ' '; }

# start LEVEL MAIN(plain|tls) [CERT] [CA(yes|no)]
start() {
    sed -e "s|^CONTINGENCY_TLS_DIR=.*|CONTINGENCY_TLS_DIR=./$out/tls|" install/test.env > "$out/main-tls.env"
    echo "CONTINGENCY_MAIN_TLS=$1" >> "$out/main-tls.env"
    if [ "${4:-no}" = yes ]; then
        in_client sh -c "cp $certs/ca.pem $out/tls/main-ca.pem && chmod 644 $out/tls/main-ca.pem"
    else
        in_client rm -f "$out/tls/main-ca.pem"
    fi
    files=$base
    [ "$2" = tls ] && files="$base $tlsmain"
    MAIN_CERT=${3:-main} $files --env-file "$out/main-tls.env" up -d --wait --no-deps --force-recreate mta main >/dev/null 2>&1 \
        || echo "(the stack did not become healthy)"
    curl -s -X DELETE http://127.0.0.1:8025/api/v1/messages >/dev/null
    sleep 2
}
send() { # subject
    in_client swaks --server 127.0.0.1:2525 --ehlo mx.sender.test --from sender@sender.test \
        --to alice@client.test --h-Subject "$1" >/dev/null 2>&1
}
wait_delivered() { # subject seconds
    i=0
    while [ "$i" -lt "$2" ]; do
        [ "$(mailpit_count "$1")" = 1 ] && { echo delivered; return; }
        sleep 1; i=$((i + 1))
    done
    echo "not delivered"
}
relay_log() { # the relay's TLS line, or its deferral, for main
    docker logs --since "$1" contingencia-release-mta-1 2>&1 |
        grep -E 'postfix/relay/smtp|postfix/relay\[|relay=main' | grep -E 'TLS|status=' | grep -v 'relay=lmtp' |
        sed -E 's/^[A-Z][a-z]{2} [ 0-9]{2} [0-9:]{8} [a-z]+ //' | tail -n 3
}

echo "# TLS on the relay to main ($(date -u '+%Y-%m-%d %H:%M UTC'))"
echo
[ -f "$certs/main.pem" ] || { echo "run renewal.sh first (test authority missing)"; exit 1; }

case_run() { # title level main cert ca subject expected
    echo "## $1"
    echo
    t=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    start "$2" "$3" "$4" "$5"
    send "$6"
    got=$(wait_delivered "$6" 25)
    echo '```'
    relay_log "$t"
    echo '```'
    check "$1" "$7" "$got"
}

case_run "may, main offers TLS (authority unknown)" may tls main no "main-tls-may" delivered
case_run "verify, main's private authority in main-ca.pem" verify tls main yes "main-tls-verify" delivered
case_run "encrypt, main does not offer TLS" encrypt plain main no "main-tls-encrypt-plain" "not delivered"
q=$(queue_count)
check "the message waits in the queue (encrypt, no TLS at main)" 1 "$q"
mta postsuper -d ALL >/dev/null 2>&1
echo
case_run "verify, main's certificate has expired" verify tls main-expired yes "main-tls-expired" "not delivered"
echo '```'
mta postqueue -p | sed -n '2,4p'
echo '```'
q=$(queue_count)
check "the message waits in the queue with the reason (expired)" 1 "$q"
echo
echo "## main gets a valid certificate again: the waiting message is delivered"
echo
# shellcheck disable=SC2086 # word lists on purpose
MAIN_CERT=main $base $tlsmain --env-file "$out/main-tls.env" up -d --wait --no-deps --force-recreate main >/dev/null 2>&1
t=$(date -u +%Y-%m-%dT%H:%M:%SZ)
mta postqueue -f
got=$(wait_delivered "main-tls-expired" 30)
echo '```'
relay_log "$t"
echo '```'
check "the waiting message after main's renewal" delivered "$got"
check "the queue is empty" 0 "$(queue_count)"
echo
in_client rm -f "$out/tls/main-ca.pem"
$base --env-file install/test.env up -d --wait --no-deps --force-recreate mta main >/dev/null 2>&1 || echo "(restore failed)"
echo "Unexpected results: $bad"
exit "$bad"
