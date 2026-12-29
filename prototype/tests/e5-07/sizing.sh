#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run on the clean host or in a container.)
#
# sizing.sh (ticket E5-07, test only): the sizing measurements, on the E5-06
# clean host (Docker in Docker) with the large state restored from its backup
# (20 domains, 1000 mailboxes): the scale installation.
#
#   sh prototype/tests/e5-06/drill.sh clean restore     (first: the large state)
#   sh prototype/tests/e5-07/sizing.sh PHASE ...         (from the repository root)
#
# Phases:
#   users     the recipients file: the 1000 mailboxes (the copy addresses left out)
#   calib     the disk cost per message: 200 plain messages and 20 with an
#             attachment, with main up, then with main down (queued), each
#             measured after the services settled (60 s)
#   up        the load profile for 15 minutes with main up (1000 per hour,
#             10 times that for 5 minutes from minute 5, 100 KB average, 5 %
#             with a 2 MB attachment), sampling every container every 15 s
#   down      the same profile with main down, then main back: the drain time
#   cold      cold start: the stack stopped (volumes kept), then started, to
#             all healthy; CPUS and MEMORY limit the clean host (the minimum
#             and the recommended host), e.g. CPUS=2 MEMORY=4g
# Results: prototype/tests/output/e5-07/sizing-<phase>.txt, and the samples in
# sizing-<phase>-stats.txt.

set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
TAG=${CONTINGENCY_TAG:-0.0.0-local}
export CONTINGENCY_TAG="$TAG"
OUT=prototype/tests/output/e5-07
DATA=prototype/tests/output/e5-06/data
mkdir -p "$OUT"
DATA_ABS=$(cd "$DATA" && (pwd -W 2>/dev/null || pwd))
E6=prototype/tests/e5-06
dc() { DRILL_DATA="$DATA_ABS" docker compose -f "$E6/drill/compose.yaml" "$@"; }
on_drill() { dc exec -T host sh -c "$*"; }
DAPP_FILES="compose.release.yaml:compose.test-overlay.yaml:$E6/compose.drill.yaml"
app() { on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES docker compose --env-file /drill/drill.env $*"; }
P=contingencia-release
HELPER="ghcr.io/antervel/contingencia/imap:$TAG"
now() { date +%s; }

# du (KB) and file count of the mail and queue volumes, and the queue length.
measure() {
    on_drill "for v in mail queue; do docker run --rm --network none --user 0:0 --label com.docker.compose.project= --label com.docker.compose.service= -v ${P}_\$v:/v:ro --entrypoint sh $HELPER -c 'echo \$(du -sk /v | cut -f1) \$(find /v -type f | wc -l)'; done" | tr '\r\n' '  '
    app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r'
}
# measure -> "mailKB mailFiles queueKB queueFiles queued"
queued() { app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r'; }
wait_queue_empty() {
    i=0
    while [ "$(queued)" != 0 ] && [ $i -lt 360 ]; do sleep 5; i=$((i + 1)); done
}
main_down() { app stop main >/dev/null 2>&1; }
main_up() { app --profile later up -d --wait main >/dev/null 2>&1; app exec -T mta postqueue -f >/dev/null 2>&1; }
load() { # NAME ARGS...: the load generator on the clean host
    name=$1; shift
    on_drill "cd /src && python3 prototype/tests/e5-07/load_profile.py --server 127.0.0.1:2525 --recipients /drill/sizing-users.txt --out /drill/sizing-$name-sent.txt $*"
}
# Sample every container every 15 s until the stop file exists.
sampler_start() { # FILE
    on_drill "rm -f /tmp/sampler.stop; (while [ ! -f /tmp/sampler.stop ]; do docker stats --no-stream --format '{{.Name}} {{.CPUPerc}} {{.MemUsage}} {{.NetIO}} {{.BlockIO}}' | sed \"s/^/\$(date +%s) /\"; sleep 15; done) > /drill/$1 2>&1 &"
}
sampler_stop() { # FILE
    on_drill "touch /tmp/sampler.stop"; sleep 16
    cp "$DATA/$1" "$OUT/$1"
}
# Per container, from a samples file: CPU % (100 % is one processor) and
# memory (MiB), average and peak; the network and disk bytes during the run
# (the samples give totals since the container started: the last minus the
# first).
summarize() { # FILE
    awk 'function bytes(v,   n) { n = v + 0
             if (v ~ /GiB$|GB$/) return n * 1e9; if (v ~ /MiB$|MB$/) return n * 1e6
             if (v ~ /KiB$|kB$/) return n * 1e3; return n }
         { n = $2; sub(/^contingencia-release-/, "", n); sub(/-1$/, "", n)
           c = $3; sub(/%/, "", c); m = bytes($4) / 1048576
           cs[n] += c; cn[n]++; if (c + 0 > cp[n] + 0) cp[n] = c; ms[n] += m; if (m > mp[n]) mp[n] = m
           if (!(n in f)) { f[n] = 1; ni0[n] = bytes($7); no0[n] = bytes($9); bi0[n] = bytes($10); bo0[n] = bytes($12) }
           ni[n] = bytes($7); no[n] = bytes($9); bi[n] = bytes($10); bo[n] = bytes($12) }
         END { printf "%-14s %8s %8s %8s %8s %10s %10s %10s %10s\n", "container", "cpu avg", "cpu peak", "mem avg", "mem peak", "net in", "net out", "disk rd", "disk wr"
               for (n in cn) printf "%-14s %7.1f%% %7.1f%% %7.0fM %7.0fM %9.1fM %9.1fM %9.1fM %9.1fM\n", n, cs[n] / cn[n], cp[n], ms[n] / cn[n], mp[n],
                   (ni[n] - ni0[n]) / 1e6, (no[n] - no0[n]) / 1e6, (bi[n] - bi0[n]) / 1e6, (bo[n] - bo0[n]) / 1e6 }' "$1" | sort
}

phase_users() {
    app exec -T imap doveadm user "'*'" 2>/dev/null | tr -d '\r' | grep -v '@copies[.]invalid$' | grep '@' > "$DATA/sizing-users.txt"
    n=$(wc -l < "$DATA/sizing-users.txt")
    echo "recipients: $n"
    [ "$n" -ge 1000 ] || { echo "FAIL: the large state has 1000 mailboxes; restore it first (drill.sh clean restore)"; exit 1; }
}

phase_calib() {
    echo "=== calib: disk per message (mail KB, mail files, queue KB, queue files, queued)"
    main_up; wait_queue_empty
    for mode in up down; do
        [ "$mode" = down ] && main_down
        for kind in plain attachment; do
            if [ "$kind" = plain ]; then n=200; args="--count 200 --attach-pct 0"; else n=20; args="--count 20 --attach-pct 100"; fi
            b=$(measure)
            load "calib-$mode-$kind" "$args --seed $(now)"
            [ "$mode" = up ] && wait_queue_empty
            sleep 60
            a=$(measure)
            echo "main $mode, $n $kind: before $b; after $a"
            sent=$(grep '^#' "$DATA/sizing-calib-$mode-$kind-sent.txt")
            echo "  $sent"
            ok=$(printf '%s\n' "$sent" | awk '{ print $5 }')
            avg=$(printf '%s\n' "$sent" | awk '{ printf "%d", $9 / $3 / 1024 }')
            [ "${ok:-0}" -gt 0 ] || { echo "  no message accepted"; continue; }
            # shellcheck disable=SC2086
            set -- $b $a
            echo "  per accepted message (average size on the wire $avg KB): mail $(( ($6 - $1) / ok )) KB; queue $(( ($8 - $3) / ok )) KB; queued $(( ${10} - $5 )); files: mail $(( $7 - $2 )), queue $(( $9 - $4 ))"
        done
    done
    main_up; wait_queue_empty
}

phase_profile() { # up|down
    mode=$1
    echo "=== $mode: the load profile for 15 minutes with main $mode"
    main_up; wait_queue_empty
    [ "$mode" = down ] && main_down
    b=$(measure)
    sampler_start "sizing-$mode-stats.txt"
    t0=$(now)
    load "$mode" --duration 900 --rate 1000 --peak-factor 10 --peak-at 300 --peak 300 --size 100 --attach-pct 5 --attach-mb 2
    echo "sent in $(( $(now) - t0 ))s"
    if [ "$mode" = down ]; then
        sleep 60
        a=$(measure)
        echo "before $b; after $a (mail KB, mail files, queue KB, queue files, queued)"
        t1=$(now)
        main_up; wait_queue_empty
        echo "main back: the queue drained in $(( $(now) - t1 ))s"
    else
        wait_queue_empty; sleep 60
        a=$(measure)
        echo "before $b; after $a (mail KB, mail files, queue KB, queue files, queued)"
    fi
    sampler_stop "sizing-$mode-stats.txt"
    summarize "$OUT/sizing-$mode-stats.txt"
    grep '^#' "$DATA/sizing-$mode-sent.txt"
    awk '$3 != "250"' "$DATA/sizing-$mode-sent.txt" | grep -v '^#' | head -n 5
}

phase_cold() {
    echo "=== cold start (CPUS=${CPUS:-unlimited} MEMORY=${MEMORY:-unlimited})"
    if [ -n "${CPUS:-}" ] || [ -n "${MEMORY:-}" ]; then
        id=$(dc ps -q host)
        docker update ${CPUS:+--cpus "$CPUS"} ${MEMORY:+--memory "$MEMORY" --memory-swap "$MEMORY"} "$id" >/dev/null
    fi
    for n in 1 2 3; do
        app --profile later down >/dev/null 2>&1
        t0=$(now)
        app --profile later up -d --wait >/dev/null 2>&1
        echo "run $n: all healthy in $(( $(now) - t0 ))s"
    done
    if [ -n "${CPUS:-}" ] || [ -n "${MEMORY:-}" ]; then
        docker update --cpus 0 --memory 0 --memory-swap -1 "$(dc ps -q host)" >/dev/null 2>&1 || true
    fi
}

[ "$#" -gt 0 ] || { sed -n '5,24p' "$0"; exit 64; }
for phase in "$@"; do
    case "$phase" in
        users) phase_users ;;
        calib) phase_calib ;;
        up|down) phase_profile "$phase" ;;
        cold) phase_cold ;;
        summary-up|summary-down) summarize "$OUT/sizing-${phase#summary-}-stats.txt" ;;
        *) echo "unknown phase $phase"; exit 64 ;;
    esac 2>&1 | tee "$OUT/sizing-$phase${CPUS:+-$CPUS}.txt"
done
