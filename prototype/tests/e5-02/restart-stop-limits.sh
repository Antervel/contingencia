#!/bin/sh
# Ticket E5-02, parts B and C: restart, stop, limits and logs, on the release
# stack with its test overlay (the fake main is needed for the queue checks).
#
#   COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml STACK_ENV_FILE=install/test.env \
#   PROJECT=contingencia-release sh prototype/tests/e5-02/restart-stop-limits.sh [section ...]
#
# Sections: kill crashloop stop queue memory logs volumes. Each prints PASS or
# FAIL lines with the measured times; the exit status is the number of FAILs.

TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
. "$TESTS_LIB_DIR/mail.sh"
: "${PROJECT:?set PROJECT to the compose project name}"

FAILS=0
ok() { echo "PASS: $1"; }
ko() { echo "FAIL: $1"; FAILS=$((FAILS + 1)); }

cid() { echo "$PROJECT-$1-1"; }
health() { docker inspect --format '{{.State.Health.Status}}' "$(cid "$1")" 2>/dev/null; }
restarts() { docker inspect --format '{{.RestartCount}}' "$(cid "$1")" 2>/dev/null; }

# Seconds until service $1 is healthy (up to $2 seconds), or "timeout".
until_healthy() {
    s=$(date +%s)
    while [ $(($(date +%s) - s)) -lt "$2" ]; do
        if [ "$(health "$1")" = "healthy" ]; then
            echo $(($(date +%s) - s))
            return 0
        fi
        sleep 1
    done
    echo timeout
    return 1
}

all_healthy() {
    for svc in admin imap dkim mta webmail; do
        until_healthy "$svc" 180 >/dev/null || return 1
    done
}

MAIL_SERVICES="admin imap dkim mta webmail"

section_kill() {
    echo "--- kill: each main process dies (SIGKILL from the host, as a crash; a"
    echo "    'docker kill' is a manual stop for Docker and is never restarted)"
    for svc in $MAIL_SERVICES; do
        before=$(restarts "$svc")
        pid=$(docker inspect --format '{{.State.Pid}}' "$(cid "$svc")")
        docker run --rm --privileged --pid=host alpine:3.20 kill -9 "$pid"
        sleep 1
        t=$(until_healthy "$svc" 180)
        after=$(restarts "$svc")
        if [ "$t" != "timeout" ] && [ "$after" -gt "$before" ]; then
            ok "kill $svc: restarted by Docker (restarts $before -> $after), healthy after ${t}s"
        else
            ko "kill $svc: not back to healthy (restarts $before -> $after, $t)"
        fi
    done
    all_healthy
}

section_crashloop() {
    echo "--- crashloop: a container that fails at once, forever"
    # An invalid message size limit makes mta stop at start (mta/apply-settings).
    (export CONTINGENCY_MESSAGE_SIZE_LIMIT=not-a-number; $COMPOSE up -d --no-deps --force-recreate mta >/dev/null 2>&1)
    s=$(date +%s)
    samples=""
    for wait in 10 20 40 60 90; do
        sleep $((wait - ($(date +%s) - s))) 2>/dev/null
        samples="$samples ${wait}s:$(restarts mta)"
    done
    state=$(docker inspect --format '{{.State.Status}}' "$(cid mta)")
    echo "restart count over time:$samples (state now: $state)"
    n=$(restarts mta)
    if [ "$n" -ge 4 ]; then
        ok "crashloop: Docker keeps restarting mta with a growing delay ($n restarts in 90s)"
    else
        ko "crashloop: only $n restarts in 90s"
    fi
    admin_reset_password
    if admin_login | grep -q 303 && [ "$(admin_get /status)" = "200" ] \
        && grep -q "restarted" "$ADMIN_PAGE"; then
        ok "crashloop: the status page shows the repeated restarts"
    else
        ko "crashloop: the status page does not show the restarts"
        grep -o "The [a-z ]* component[^<]*" "$ADMIN_PAGE" | head -n 3
    fi
    $COMPOSE up -d --no-deps --force-recreate mta >/dev/null 2>&1
    until_healthy mta 120 >/dev/null && ok "crashloop: repaired, mta healthy again" || ko "crashloop: mta not healthy after the repair"
}

section_stop() {
    echo "--- stop: measured stop times and exit codes"
    for svc in webmail mta dkim imap admin; do
        s=$(date +%s%N)
        $COMPOSE stop "$svc" >/dev/null 2>&1
        e=$(date +%s%N)
        code=$(docker inspect --format '{{.State.ExitCode}}' "$(cid "$svc")")
        ms=$(((e - s) / 1000000))
        echo "stop $svc: ${ms} ms, exit code $code"
        case "$code" in
            0|143) ok "stop $svc: clean exit ($code) in ${ms} ms" ;;
            *) ko "stop $svc: exit code $code after ${ms} ms" ;;
        esac
    done
    $COMPOSE up -d >/dev/null 2>&1
    all_healthy && ok "stop: started again, all healthy" || ko "stop: not all healthy after the start"
}

section_queue() {
    echo "--- queue: stop and down lose no queued mail"
    reset_state
    $COMPOSE stop main >/dev/null 2>&1
    for i in 1 2 3; do
        send_msg "sender@sender.test" "alice@client.test" "E5-02 queue $i" "queued $i" >/dev/null 2>&1
    done
    wait_for_queue_at_least 3 30 && ok "queue: 3 messages queued while main is down" || ko "queue: messages not queued"
    # main stays stopped: the mail must still be in the queue after each step.
    $COMPOSE stop >/dev/null 2>&1
    $COMPOSE start $MAIL_SERVICES >/dev/null 2>&1
    all_healthy
    n=$(queue_pending_count)
    [ "${n:-0}" -ge 3 ] && ok "queue: $n messages still queued after stop/start" || ko "queue: $n queued after stop/start"
    $COMPOSE down >/dev/null 2>&1
    $COMPOSE up -d config-init $MAIL_SERVICES >/dev/null 2>&1
    all_healthy
    n=$(queue_pending_count)
    [ "${n:-0}" -ge 3 ] && ok "queue: $n messages still queued after down/up" || ko "queue: $n queued after down/up"
    $COMPOSE up -d main >/dev/null 2>&1
    sleep 3
    $COMPOSE exec -T mta postqueue -f >/dev/null 2>&1
    # Each message goes to main and its copy to alice's mailbox.
    if wait_for_queue_empty 120; then
        ok "queue: the queue drained after main came back"
    else
        ko "queue: messages left in the queue"
    fi
    c=$(sh "$SCRIPT_DIR/sink.sh" count 2>/dev/null | grep -o '[0-9]*' | head -n 1)
    [ "${c:-0}" -ge 3 ] && ok "queue: main received the $c messages" || ko "queue: main received ${c:-0}"
}

section_memory() {
    echo "--- memory: a process over the memory limit"
    others=""
    for svc in admin imap mta webmail; do others="$others $svc:$(restarts "$svc")"; done
    # dkim has a 256 MB limit: allocate 400 MB inside it.
    docker exec "$(cid dkim)" python3 -c "a = bytearray(400 * 1024 * 1024); import time; time.sleep(5)" >/dev/null 2>&1
    code=$?
    oom=$(docker inspect --format '{{.State.OOMKilled}}' "$(cid dkim)")
    echo "allocation exit code $code (137 = killed), container OOMKilled=$oom"
    [ "$code" = "137" ] && ok "memory: the process over the limit was killed" || ko "memory: allocation exit $code"
    t=$(until_healthy dkim 120)
    [ "$t" != "timeout" ] && ok "memory: dkim healthy (${t}s)" || ko "memory: dkim not healthy"
    now=""
    for svc in admin imap mta webmail; do now="$now $svc:$(restarts "$svc")"; done
    [ "$others" = "$now" ] && ok "memory: no other container restarted ($now)" || ko "memory: others changed ($others ->$now)"

    # The mail server with a process over its limit while mail arrives.
    reset_state
    docker exec -d "$(cid mta)" sh -c 'exec perl -e "\$x = q(x) x (700 * 1024 * 1024); sleep 20"' >/dev/null 2>&1 \
        || docker exec -d "$(cid mta)" sh -c 'head -c 700m /dev/zero | tail > /dev/null' >/dev/null 2>&1
    sent=0
    for i in 1 2 3 4 5; do
        if send_msg "sender@sender.test" "alice@client.test" "E5-02 memory $i" "memory $i" >/dev/null 2>&1; then
            sent=$((sent + 1))
        fi
        sleep 1
    done
    echo "accepted by mta during the memory pressure: $sent of 5 (a refused one is retried by its sender)"
    until_healthy mta 180 >/dev/null
    $COMPOSE exec -T mta postqueue -f >/dev/null 2>&1
    if wait_for_sink "$sent" 120; then
        ok "memory: every accepted message ($sent) reached main; none lost"
    else
        ko "memory: accepted $sent, main has $(sh "$SCRIPT_DIR/sink.sh" count 2>/dev/null)"
    fi
}

section_logs() {
    echo "--- logs: a log flood stays within the limit (10 MB x 5 files)"
    id=$(docker inspect --format "{{.Id}}" "$(cid mta)")
    # 120 MB of log lines through the mail server's own logger (postlog), the
    # path of every mta log line (no one can write to the main process's output).
    docker exec "$(cid mta)" sh -c 'yes "E5-02 log flood line padding padding padding padding padding" | head -c 125829120 | postlog -t flood >/dev/null 2>&1'
    sleep 2
    du=$(docker run --rm --privileged --pid=host alpine:3.20 nsenter -t 1 -m -- sh -c "du -sk /var/lib/docker/containers/$id/ | cut -f1; ls -la /var/lib/docker/containers/$id/ | grep json" 2>/dev/null)
    echo "$du"
    kb=$(echo "$du" | head -n 1)
    if [ -n "$kb" ] && [ "$kb" -ge 40000 ] && [ "$kb" -le 53248 ]; then
        ok "logs: the container's log folder holds ${kb} KB after a 120 MB flood (limit 50 MB)"
    else
        ko "logs: ${kb:-unknown} KB after the flood"
    fi
    lines=$(docker logs "$(cid mta)" 2>&1 | wc -l)
    echo "history kept: $lines lines readable with docker logs"
}

states() {
    for svc in $MAIL_SERVICES; do
        printf '%s:%s ' "$svc" "$(docker inspect --format '{{.State.Status}}/{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$(cid "$svc")" 2>/dev/null || echo none)"
    done
}

section_order() {
    echo "--- order: dependents wait for a broken dependency (step 4)"
    # admin broken: an invalid state file. Nothing else may start.
    $COMPOSE stop >/dev/null 2>&1
    $COMPOSE rm -f $MAIL_SERVICES >/dev/null 2>&1
    docker run --rm --user 9999:9999 -v "${PROJECT}_config:/vol" alpine:3.20 sh -c 'cp /vol/mail.toml /vol/mail.toml.e502 && echo "not = [valid" >> /vol/mail.toml'
    out=$($COMPOSE up -d config-init $MAIL_SERVICES 2>&1 | tail -n 1)
    echo "admin broken: compose says: $out"
    echo "admin broken: states: $(states)"
    s=$(states)
    case "$s" in
        *"imap:created"*"dkim:created"*"mta:created"*"webmail:created"*) ok "order: with admin unhealthy, imap, dkim, mta and webmail never start" ;;
        *) ko "order: a dependent started while admin is unhealthy ($s)" ;;
    esac
    docker run --rm --user 9999:9999 -v "${PROJECT}_config:/vol" alpine:3.20 sh -c 'mv /vol/mail.toml.e502 /vol/mail.toml'
    until_healthy admin 120 >/dev/null
    $COMPOSE up -d config-init $MAIL_SERVICES >/dev/null 2>&1
    all_healthy && ok "order: repaired, all healthy" || ko "order: not healthy after the repair"

    # dkim broken: its key is missing. mta (and so webmail) must wait.
    $COMPOSE stop >/dev/null 2>&1
    $COMPOSE rm -f $MAIL_SERVICES >/dev/null 2>&1
    docker run --rm --user 9999:9999 -v "${PROJECT}_dkim-keys:/vol" alpine:3.20 sh -c 'mv /vol/client.test/client.test.key /vol/client.test/client.test.key.e502'
    out=$($COMPOSE up -d config-init $MAIL_SERVICES 2>&1 | tail -n 1)
    echo "dkim broken: compose says: $out"
    echo "dkim broken: states: $(states)"
    s=$(states)
    case "$s" in
        *"dkim:running/healthy"*) ko "order: dkim healthy without its key ($s)" ;;
        *"admin:running/healthy"*"imap:running/healthy"*"mta:created"*"webmail:created"*) ok "order: with dkim unhealthy, mta and webmail never start" ;;
        *) ko "order: unexpected states with dkim broken ($s)" ;;
    esac
    docker run --rm --user 9999:9999 -v "${PROJECT}_dkim-keys:/vol" alpine:3.20 sh -c 'mv /vol/client.test/client.test.key.e502 /vol/client.test/client.test.key'
    $COMPOSE up -d config-init $MAIL_SERVICES >/dev/null 2>&1
    all_healthy && ok "order: repaired, all healthy" || ko "order: not healthy after the repair"
    $COMPOSE up -d >/dev/null 2>&1
}

section_powerloss() {
    echo "--- powerloss: every main process killed at once (laptop stand-in for a power-off)"
    reset_state
    $COMPOSE stop main >/dev/null 2>&1
    send_msg "sender@sender.test" "alice@client.test" "E5-02 powerloss" "queued before the power loss" >/dev/null 2>&1
    wait_for_queue_at_least 1 30
    pids=""
    for svc in $MAIL_SERVICES; do pids="$pids $(docker inspect --format '{{.State.Pid}}' "$(cid "$svc")")"; done
    for svc in $MAIL_SERVICES; do eval "before_$svc=$(restarts "$svc")"; done
    t0=$(date +%s)
    # shellcheck disable=SC2086
    docker run --rm --privileged --pid=host alpine:3.20 kill -9 $pids
    for svc in $MAIL_SERVICES; do
        while [ "$(restarts "$svc")" = "$(eval echo \$before_$svc)" ]; do sleep 0.5; done
    done
    # The health status of a restarted container starts over: wait for the
    # first check of the new start.
    for svc in $MAIL_SERVICES; do
        started=$(docker inspect --format '{{.State.StartedAt}}' "$(cid "$svc")" | cut -c1-26)
        while :; do
            last=$(docker inspect --format '{{range .State.Health.Log}}{{.ExitCode}} {{.End.Format "2006-01-02T15:04:05.000000"}};{{end}}' "$(cid "$svc")" | tr ";" "\n" | grep "^0 " | tail -n 1 | cut -d" " -f2)
            [ -n "$last" ] && [ "$(printf '%s\n%s\n' "$started" "$last" | sort | tail -n 1)" = "$last" ] && break
            sleep 0.5
        done
    done
    all_healthy
    echo "all healthy $(($(date +%s) - t0))s after the kill"
    ok "powerloss: all five healthy again by themselves after $(($(date +%s) - t0))s"
    n=$(queue_pending_count)
    [ "${n:-0}" -ge 1 ] && ok "powerloss: the queued message survived ($n in the queue)" || ko "powerloss: the queue is empty"
    $COMPOSE start main >/dev/null 2>&1
    ensure_services
    sleep 3
    $COMPOSE exec -T mta postqueue -f >/dev/null 2>&1
    wait_for_sink 1 120 && ok "powerloss: delivered once main is back" || ko "powerloss: not delivered"
    imap_wait_ready alice@client.test alice-pass 1 60 && ok "powerloss: the mailbox copy is there" || ko "powerloss: no mailbox copy"
}

section_volumes() {
    echo "--- volumes: explicit names, kept by down"
    for v in config dkim-keys mail queue webmail-db; do
        if docker volume inspect "${PROJECT}_$v" >/dev/null 2>&1; then
            ok "volume ${PROJECT}_$v exists after the down/up of the queue section"
        else
            ko "volume ${PROJECT}_$v missing"
        fi
    done
}

SECTIONS="${*:-kill crashloop stop queue memory logs volumes}"
. "$TESTS_LIB_DIR/admin.sh"
for s in $SECTIONS; do
    "section_$s"
done
echo "failures: $FAILS"
exit "$FAILS"
