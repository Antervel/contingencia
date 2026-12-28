#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run on the clean host or in a container.)
# loop.sh (ticket E5-06): backups taken while mail arrives restore without
# corruption. CYCLES times (default 20): back up the source test stack while
# a sender sends a message every 2 seconds to its port 25, restore the backup
# on the emptied clean host (drill.sh clean must have run), and check:
#   - restore.sh verified every checksum and the appliance came up;
#   - the keys are byte-identical to the source's (drill.sh backup recorded
#     them in keys-before.txt);
#   - imap reports no corrupted index;
#   - once the restored queue is delivered: nothing is lost (the stored
#     messages are at least the message files of the backup's mail part), each
#     queued message adds at most one copy, and main receives no message twice
#     and no more than the queue held. (A queued message may wait only for its
#     copy: one that arrived while imap was stopped for the mail copy has its
#     original at main already. The first run of this test counted the stored
#     messages before the queue was delivered, and flagged those cycles.)
#
#   CYCLES=20 sh prototype/tests/e5-06/loop.sh       (from the repository root)
#
# Results: prototype/tests/output/e5-06/loop.txt (one line per cycle).
set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
TAG=${CONTINGENCY_TAG:-0.0.0-local}
export CONTINGENCY_TAG="$TAG"
CYCLES=${CYCLES:-20}
E=prototype/tests/e5-06
OUT=prototype/tests/output/e5-06
DATA=$OUT/data
LOOP=$DATA/loop
mkdir -p "$LOOP"
DATA_ABS=$(cd "$DATA" && (pwd -W 2>/dev/null || pwd))
SRC="docker compose --env-file install/test.env -f compose.release.yaml -f compose.test-overlay.yaml --profile test"
FILES="compose.release.yaml:compose.test-overlay.yaml:$E/compose.drill.yaml"
HELPER="ghcr.io/antervel/contingencia/imap:$TAG"
PY=${PY:-python3}

dc() { DRILL_DATA="$DATA_ABS" docker compose -f "$E/drill/compose.yaml" "$@"; }
on_drill() { dc exec -T host sh -c "$*"; }
app() { on_drill "cd /src && COMPOSE_FILE=$FILES docker compose --env-file /drill/drill.env $*"; }
log() { echo "$*" | tee -a "$OUT/loop.txt"; }
now() { date +%s; }
pyfile() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }

# The sender: a message every 2 seconds, to mailboxes of the large state.
TRAFFIC=$LOOP/traffic.on
traffic() {
    n=0; ok=0; refused=0
    while [ -e "$TRAFFIC" ]; do
        n=$((n + 1))
        d=$(printf 'big%02d.test' $((n % 16 + 1))); u=$(printf 'u%02d' $((n % 60 + 1)))
        if "$PY" "$(pyfile "$E/smtp_probe.py")" 127.0.0.1:2525 sender@sender.test "$u@$d" "loop-$n@sender.test" >/dev/null 2>&1; then
            ok=$((ok + 1)); else refused=$((refused + 1)); fi
        echo "$n $ok $refused" > "$LOOP/traffic.count"
        sleep 2
    done
}

: > "$OUT/loop.txt"
log "=== $CYCLES backup and restore cycles under traffic"
$SRC up -d main >/dev/null 2>&1
$SRC exec -T mta postqueue -f >/dev/null 2>&1
sleep 20
log "source queue at the start: $($SRC exec -T mta sh -c 'postqueue -j | wc -l' | tr -d ' \r')"
touch "$TRAFFIC"
traffic &
TPID=$!
trap 'rm -f "$TRAFFIC"' EXIT
PASSES=0
i=0
while [ "$i" -lt "$CYCLES" ]; do
    i=$((i + 1))
    fails=""
    sleep 10
    # 1. Back up the source while mail arrives.
    t0=$(now)
    if ! sh install/backup.sh --env install/test.env --dest "$LOOP" --encrypt "$DATA/pass.txt" > "$LOOP/backup.log" 2>&1; then
        fails="$fails backup"
    fi
    tb=$(($(now) - t0))
    b=$(find "$LOOP" -maxdepth 1 -name 'contingency-backup-*' | sort | tail -n 1)
    bn=${b##*/}
    win=$(sed -n 's/^window\.\(.*\)_seconds=/\1 /p' "$b/MANIFEST" | tr '\n' ' ')
    qb=$(sed -n 's/^queue.files=//p' "$b/MANIFEST")
    # The message files of the backup's mail part (cur/ and new/).
    want=$(gpg --batch --quiet --pinentry-mode loopback --passphrase-file "$DATA/pass.txt" -d "$b/files-mail.sha256.gpg" | grep -c '/Maildir/\(cur\|new\)/')
    # 2. Restore on the emptied clean host.
    app --profile later --profile test down -v >/dev/null 2>&1
    t0=$(now)
    if ! on_drill "cd /src && COMPOSE_FILE=$FILES sh install/restore.sh --env /drill/drill.env --decrypt /drill/pass.txt --from /drill/loop/$bn" > "$LOOP/restore.log" 2>&1; then
        fails="$fails restore"
    fi
    tr_=$(($(now) - t0))
    # 3. Checks.
    on_drill "docker run --rm --network none --user 0:0 -v contingencia-release_dkim-keys:/v:ro --entrypoint sh $HELPER -c 'cd /v && find . -type f | sort | xargs sha256sum'" > "$LOOP/keys.txt"
    diff -q "$OUT/keys-before.txt" "$LOOP/keys.txt" >/dev/null || fails="$fails keys"
    corrupt=$(app logs imap 2>&1 | grep -ci 'corrupt' || true)
    [ "$corrupt" = 0 ] || fails="$fails index"
    app --profile later up -d main >/dev/null 2>&1
    on_drill 'i=0; until curl -sf http://127.0.0.1:8025/api/v1/messages >/dev/null; do sleep 1; i=$((i+1)); [ $i -gt 60 ] && break; done'
    app exec -T mta postqueue -f >/dev/null 2>&1
    j=0
    while [ "$j" -lt 120 ]; do
        q=$(app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r')
        [ "$q" = 0 ] && break
        sleep 3; j=$((j + 3)); app exec -T mta postqueue -f >/dev/null 2>&1
    done
    sink=$(on_drill 'curl -sf "http://127.0.0.1:8025/api/v1/messages?limit=5000" | python3 -c "import json,sys,collections; d=json.load(sys.stdin); c=collections.Counter(m[\"MessageID\"] for m in d[\"messages\"]); print(len(c), sum(v-1 for v in c.values()))"')
    distinct=${sink% *}; dups=${sink#* }
    { [ "$q" = 0 ] && [ "$dups" = 0 ] && [ "$distinct" -le "$qb" ]; } || fails="$fails queue"
    got=$(app exec -T imap doveadm -f tab mailbox status -A messages INBOX 2>/dev/null | awk '$1 !~ /@copies[.]invalid$/ && NR > 1 {s += $NF} END {print s + 0}')
    { [ "$got" -ge "$want" ] && [ "$got" -le $((want + qb)) ]; } || fails="$fails stored"
    if [ -z "$fails" ]; then PASSES=$((PASSES + 1)); r=PASS; else r="FAIL:$fails"; fi
    log "cycle $i: $r; backup ${tb}s (stopped: $win), restore ${tr_}s; keys same; stored $got of $want, corrupt $corrupt; queue $qb, at main $distinct distinct, $dups duplicates; traffic (sent ok refused) $(cat "$LOOP/traffic.count")"
    if [ -z "$fails" ]; then
        # The backups of this test are test data: keep only the last one.
        find "$LOOP" -maxdepth 1 -name 'contingency-backup-*' ! -name "$bn" -exec rm -rf {} +
    else
        cp "$LOOP/backup.log" "$OUT/loop-cycle$i-backup.log"; cp "$LOOP/restore.log" "$OUT/loop-cycle$i-restore.log"
    fi
done
rm -f "$TRAFFIC"
wait "$TPID" 2>/dev/null
log "=== $PASSES of $CYCLES cycles passed; traffic (sent ok refused): $(cat "$LOOP/traffic.count")"
