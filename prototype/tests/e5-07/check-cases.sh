#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run inside containers.)
#
# check-cases.sh (ticket E5-07, step 8): produce each condition install/check.sh
# must report, for real on the test stack, and check its exit code and its
# message. Then put everything back. Run from the repository root, on the
# laptop's test stack (the release definition with the test overlay):
#
#   PATH="<dir with a python3>:$PATH" COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml \
#       STACK_ENV_FILE=install/test.env CONTINGENCY_TAG=0.0.0-local \
#       sh prototype/tests/e5-07/check-cases.sh [CASE ...]
#
# Cases (default: all, in this order): healthy stopped unhealthy cert outage
# queue-age crash key journal space clock backup drift. Results:
# prototype/tests/output/e5-07/cases.txt (one PASS or FAIL line per check, and
# the status line check.sh printed).
#
# Simulated, not real, and said so in the results: the journal conditions
# (lines appended to the test journal, as a failed rollback cannot be caused
# without a failpoint build), the clock (a stand-in timedatectl: Docker Desktop
# has none; the real test is pending: test host) and the space thresholds (the
# laptop's volumes share one large disk: the thresholds are raised above the
# free percentage instead; real full volumes were tested in E5-06).

set -u
# On Git Bash only the helper containers get their paths unconverted: the
# Compose command of the suite ($COMPOSE, with -f /c/... paths) and check.sh's
# curl and openssl need the conversion.
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
# shellcheck source=prototype/tests/lib/mail.sh
. "$TESTS_LIB_DIR/mail.sh"
# shellcheck source=prototype/tests/lib/admin.sh
. "$TESTS_LIB_DIR/admin.sh"

OUT=prototype/tests/output/e5-07
mkdir -p "$OUT"
RES="$OUT/cases.txt"
ENV=install/test.env
TAG=${CONTINGENCY_TAG:?set CONTINGENCY_TAG}
P=$(sed -n 's/^COMPOSE_PROJECT_NAME=//p' "$ENV" | tr -d '\r')
HELPER="ghcr.io/antervel/contingencia/imap:$TAG"
W="$OUT/work"
mkdir -p "$W"

log() { echo "$*" | tee -a "$RES"; }
# vol VOLUME ro|rw COMMAND: a command in a helper on one volume.
vol() {
    MSYS_NO_PATHCONV=1 docker run --rm --network none --user 0:0 --label com.docker.compose.project= \
        --label com.docker.compose.service= -v "${P}_$1:/v:$2" --entrypoint sh "$HELPER" -c "$3"
}
# expect CASE CODE PATTERN [check.sh options]: run check.sh, check both.
expect() {
    name=$1; want=$2; pattern=$3; shift 3
    t0=$(date +%s)
    got=$(sh install/check.sh --env "$ENV" "$@" 2>&1)
    rc=$?
    secs=$(( $(date +%s) - t0 ))
    if [ "$rc" = "$want" ] && printf '%s\n' "$got" | tail -n 1 | grep -q -- "$pattern"; then
        log "PASS $name: exit $rc (${secs}s): $(printf '%s\n' "$got" | tail -n 1)"
    else
        log "FAIL $name: exit $rc, wanted $want and /$pattern/ (${secs}s): $(printf '%s\n' "$got" | tail -n 1)"
    fi
}
wait_healthy() { # SERVICE
    i=0
    while [ $i -lt 60 ]; do
        s=$(docker inspect -f '{{.State.Health.Status}}' "$($COMPOSE ps -q "$1")" 2>/dev/null)
        [ "$s" = healthy ] && return 0
        sleep 2; i=$((i + 1))
    done
    log "(note: $1 not healthy after 120 s)"
}
all_up() {
    $COMPOSE --profile test up -d --wait >/dev/null 2>&1 || true
}
# The fixture domain outside.test has no signing key on purpose (scenarios
# test that): give it one for these cases, so that the healthy baseline is OK,
# and take it away at the end.
key_fixture() {
    vol dkim-keys rw 'mkdir -p /v/outside.test && cp /v/client.test/client.test.key /v/outside.test/outside.test.key && chown -R --reference=/v/client.test /v/outside.test'
}
key_fixture_remove() { vol dkim-keys rw 'rm -rf /v/outside.test'; }

case_healthy() {
    log "=== healthy: everything up, main up, queue empty"
    expect healthy 0 '^OK: main reachable; queue empty'
    t0=$(date +%s%N); sh install/check.sh --env "$ENV" >/dev/null 2>&1
    log "runtime on a healthy system: $(( ($(date +%s%N) - t0) / 1000000 )) ms (limit 10 s)"
}

case_stopped() {
    log "=== stopped: each service stopped in turn"
    # admin last: its reconcile at start repairs a service it finds stopped
    # (in the first run it started dkim again), which is right, but not the
    # case under test.
    for s in dkim imap mta webmail admin; do
        $COMPOSE stop "$s" >/dev/null 2>&1
        expect "stopped-$s" 2 "$s is not running"
        $COMPOSE start "$s" >/dev/null 2>&1
        wait_healthy "$s"
    done
    all_up
    expect "stopped-recovered" 0 '^OK:'
}

case_unhealthy() {
    log "=== unhealthy: admin's state file made invalid (admin's health check fails)"
    vol config rw 'cp -p /v/settings.toml /v/settings.toml.check-case && echo "this is not = valid = toml" >> /v/settings.toml'
    i=0
    while [ $i -lt 45 ]; do
        [ "$(docker inspect -f '{{.State.Health.Status}}' "$($COMPOSE ps -q admin)")" = unhealthy ] && break
        sleep 2; i=$((i + 1))
    done
    expect unhealthy-admin 2 'admin is unhealthy'
    vol config rw 'mv /v/settings.toml.check-case /v/settings.toml'
    wait_healthy admin
    expect unhealthy-recovered 0 '^OK:'
}

case_cert() {
    log "=== cert: a certificate 10 days from expiry (warning), 5 days (critical), expired (critical)"
    host=$(sed -n 's/^CONTINGENCY_PUBLIC_HOSTNAME=//p' "$ENV" | tr -d '\r')
    for d in 10 5 0; do
        mkdir -p "$W/tls-$d"
        if [ "$d" = 0 ]; then
            # Expired: valid from 3 days ago to 1 day ago.
            MSYS2_ARG_CONV_EXCL=/CN= openssl req -x509 -newkey rsa:2048 -nodes -keyout "$W/tls-$d/key.pem" -out "$W/tls-$d/cert.pem" \
                -subj "/CN=$host" -addext "subjectAltName=DNS:$host" -not_before "$(date -u -d '-3 days' +%Y%m%d%H%M%SZ)" \
                -not_after "$(date -u -d '-1 day' +%Y%m%d%H%M%SZ)" >/dev/null 2>&1
        else
            MSYS2_ARG_CONV_EXCL=/CN= openssl req -x509 -newkey rsa:2048 -nodes -keyout "$W/tls-$d/key.pem" -out "$W/tls-$d/cert.pem" \
                -subj "/CN=$host" -addext "subjectAltName=DNS:$host" -days "$d" >/dev/null 2>&1
        fi
        cat "$W/tls-$d/cert.pem" "$W/tls-$d/key.pem" > "$W/tls-$d/mail.pem"
        sed "s#^CONTINGENCY_TLS_DIR=.*#CONTINGENCY_TLS_DIR=$W/tls-$d#" "$ENV" > "$W/env-$d"
    done
    ENV_SAVED=$ENV
    ENV="$W/env-10"; expect cert-10-days 1 'expires on .*within 21 days'
    ENV="$W/env-5"; expect cert-5-days 2 'within 7 days; renew it now'
    ENV="$W/env-0"; expect cert-expired 2 'EXPIRED'
    ENV=$ENV_SAVED
}

case_outage() {
    log "=== outage: main down, mail queued (the situation the product exists for: no alarm)"
    reset_state
    $COMPOSE stop main >/dev/null 2>&1
    for n in 1 2 3; do send_msg sender@sender.test alice@client.test "check outage $n" "body" >/dev/null; done
    sleep 5
    expect outage 0 '^OK: main unreachable; queue [0-9]* (oldest'
    # The same with the age threshold already passed (1 minute): still no
    # alarm while main is unreachable.
    sleep 65
    expect outage-old-queue 0 '^OK: main unreachable; queue' --queue-warn 1 --queue-crit 2
}

case_queue_age() {
    log "=== queue-age: main back but the queue not leaving (age over the threshold while main is reachable)"
    # main up again; the queued messages wait for Postfix's next retry
    # (minutes), so the queue is old while main is reachable.
    $COMPOSE --profile test up -d --wait main >/dev/null 2>&1
    expect queue-age-warning 1 'queue: the oldest message is [0-9]* minutes old while main is reachable' --queue-warn 1 --queue-crit 600
    expect queue-age-critical 2 'queue: the oldest message is [0-9]* minutes old while main is reachable' --queue-warn 0 --queue-crit 1
    $COMPOSE exec -T mta postqueue -f >/dev/null 2>&1
    wait_for_queue_empty 120 >/dev/null 2>&1 || true
    expect queue-age-recovered 0 '^OK: main reachable; queue empty' --queue-warn 1 --queue-crit 600
}

case_after_backup() {
    log "=== after-backup: backup.sh stops and starts imap, webmail and mta (no false alarm afterwards)"
    rm -rf "$W/backup-run"; mkdir -p "$W/backup-run"
    sh install/backup.sh --env "$ENV" --dest "$W/backup-run" --parts config,mail,queue,webmail >/dev/null 2>&1
    log "backup.sh exit $?"
    expect after-backup 0 '^OK: main reachable; queue empty' --backup-dir "$W/backup-run"
    rm -rf "$W/backup-run"
}

case_crash() {
    log "=== crash: mta's master process (PID 1) ended from inside, no docker command: a crash, then three in a row (a crash loop), then a minute later"
    crash_once() {
        # SIGKILL to PID 1 from inside is ignored by the kernel; master ends
        # on TERM, and the restart policy starts it again.
        # kill is a shell builtin there (the image has no kill program).
        $COMPOSE exec -T mta sh -c 'kill -TERM 1' >/dev/null 2>&1
        sleep 3
        wait_healthy mta
    }
    # The restart count is since the container was created: start from a new
    # mta container (an upgrade recreates it too).
    $COMPOSE up -d --force-recreate --wait mta >/dev/null 2>&1
    crash_once
    sleep 60
    expect crash-once 1 'mta was restarted after a crash 1 minutes ago (1 restarts'
    crash_once; crash_once
    expect crash-loop 2 'mta is in a crash loop'
    sleep 60
    expect crash-loop-over 1 'mta was restarted after a crash 1 minutes ago'
    log "(the warning clears an hour after the last restart; the count resets when the container is recreated)"
}

case_key() {
    log "=== key: a signing key folder removed"
    vol dkim-keys rw 'mv /v/other.test /v/other.test.check-case'
    expect key-missing 1 'the signing key is missing for: other.test'
    vol dkim-keys rw 'mv /v/other.test.check-case /v/other.test'
    expect key-back 0 '^OK:'
}

case_journal() {
    log "=== journal (simulated): lines appended to the test journal"
    vol config rw 'cp -p /v/journal /v/journal.check-case'
    now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    old=$(date -u -d '-20 minutes' +%Y-%m-%dT%H:%M:%SZ)
    vol config rw "echo '9999999990-1 $old begin old=0 new=0 check case' >> /v/journal; echo '9999999990-1 $old step-begin reload:mta' >> /v/journal"
    expect journal-unfinished 1 'admin: an apply did not finish'
    vol config rw "echo '9999999990-1 $now end Failed and rollback failed (failing step: check case; error: simulated)' >> /v/journal"
    expect journal-rollback-failed 2 'rollback failed (inconsistent)'
    vol config rw 'mv /v/journal.check-case /v/journal'
    expect journal-restored 0 '^OK:'
}

case_space() {
    log "=== space (thresholds raised above the laptop disk's free percentage; real full volumes: E5-06)"
    free=$(sh install/check.sh --env "$ENV" --detail | sed -n 's/^ok: config: \([0-9]*\)% free.*/\1/p')
    expect space-warning 1 'config: [0-9]*% free' --space-warn $((free + 1)) --space-crit 1
    expect space-critical 2 'config: [0-9]*% free' --space-warn $((free + 2)) --space-crit $((free + 1))
}

case_clock() {
    log "=== clock (simulated: a stand-in timedatectl; Docker Desktop has none; real test pending: test host)"
    mkdir -p "$W/bin"
    printf '#!/bin/sh\necho no\n' > "$W/bin/timedatectl"; chmod +x "$W/bin/timedatectl"
    PATH="$W/bin:$PATH" expect clock-unsynchronized 1 'the host clock is not synchronized'
    printf '#!/bin/sh\necho yes\n' > "$W/bin/timedatectl"
    PATH="$W/bin:$PATH" expect clock-synchronized 0 '^OK:'
    expect clock-skipped 0 '^OK:' --no-clock
}

case_backup() {
    log "=== backup age"
    mkdir -p "$W/backups/none" "$W/backups/old/contingency-backup-20261201T000000Z" "$W/backups/new"
    echo "created=20261201T000000Z" > "$W/backups/old/contingency-backup-20261201T000000Z/MANIFEST"
    stamp=$(date -u +%Y%m%dT%H%M%SZ)
    mkdir -p "$W/backups/new/contingency-backup-$stamp"
    echo "created=$stamp" > "$W/backups/new/contingency-backup-$stamp/MANIFEST"
    expect backup-none 1 'backup: none in' --backup-dir "$W/backups/none"
    expect backup-old 1 'backup: the newest is [0-9]* days old' --backup-dir "$W/backups/old"
    expect backup-new 0 '^OK:' --backup-dir "$W/backups/new"
    expect backup-not-set 0 '^OK:'
}

case_drift() {
    log "=== drift: a generated file changed by hand; admin's periodic check (every 5 minutes) logs it"
    $COMPOSE exec -T admin sh -c 'echo "# check case" >> /data/config/generated/postfix/transport'
    i=0
    while [ $i -lt 70 ]; do
        $COMPOSE logs --since 11m admin 2>&1 | grep -q ' drift' && break
        sleep 10; i=$((i + 1))
    done
    expect drift 1 'admin: drift found by its periodic check'
    admin_reset_password >/dev/null 2>&1; admin_login >/dev/null; admin_form /status/reapply >/dev/null
    log "re-apply: $(admin_result 2>/dev/null | head -n 1)"
    log "(the drift line stays in admin's log for 11 minutes after the last periodic check that found it)"
}

: > "$RES"
log "check.sh cases, $(date -u +%Y-%m-%dT%H:%M:%SZ), stack: $COMPOSE_FILE"
all_up
# New containers: a restart count left by an earlier run (crashes) would be
# reported for an hour.
[ -z "$*" ] && $COMPOSE up -d --force-recreate --wait admin dkim imap mta webmail >/dev/null 2>&1
key_fixture
# crash last: a crash is reported for an hour.
cases=${*:-healthy stopped unhealthy cert outage queue-age key journal space clock backup after-backup drift crash}
for c in $cases; do
    "case_$(echo "$c" | tr - _)"
done
key_fixture_remove
# A re-apply while the stand-in key existed listed it in the signer's table;
# without the key the signer is unhealthy. A re-apply now lists it no more.
admin_reset_password >/dev/null 2>&1; admin_login >/dev/null; admin_form /status/reapply >/dev/null
log "final re-apply: $(admin_result 2>/dev/null | head -n 1)"
log "=== $(grep -c '^PASS' "$RES") PASS, $(grep -c '^FAIL' "$RES") FAIL"
