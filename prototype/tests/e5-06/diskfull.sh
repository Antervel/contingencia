#!/bin/sh
# shellcheck disable=SC2015,SC2016
# (SC2015: log always succeeds; SC2016: single-quoted commands run on the
#  clean host or in a container, and expand there.)
# diskfull.sh (ticket E5-06): what the appliance does when a volume fills up,
# and how it recovers. Runs on the clean host of the restore drill (drill.sh
# clean must have run): each volume gets its own small ext4 file system (a
# loop device), so that one volume can be filled at a time; a file FILL takes
# the space, and removing it is the recovery.
#
#   sh prototype/tests/e5-06/diskfull.sh PHASE...    (from the repository root)
#
# Phases: setup, queue, mail, config, keys, inodes, down. Results:
# prototype/tests/output/e5-06/full-<phase>.txt.
#
# Sizes: queue 256 MB (Postfix refuses mail below 1.5 x the message size
# limit, 15 MB, about 6%: so the guard's 20% and 10% come first), mail 64 MB,
# config 32 MB, keys 16 MB; the inode test: a queue with 2048 inodes.
set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
TAG=${CONTINGENCY_TAG:-0.0.0-local}
export CONTINGENCY_TAG="$TAG"
E=prototype/tests/e5-06
OUT=prototype/tests/output/e5-06
DATA=$OUT/data
DATA_ABS=$(cd "$DATA" && (pwd -W 2>/dev/null || pwd))
P=contingencia-release
HELPER="ghcr.io/antervel/contingencia/imap:$TAG"

dc() { DRILL_DATA="$DATA_ABS" docker compose -f "$E/drill/compose.yaml" "$@"; }
on_drill() { dc exec -T host sh -c "$*"; }
FILES="compose.release.yaml:compose.test-overlay.yaml:$E/compose.drill.yaml"
ENVS="COMPOSE_FILE=$FILES STACK_ENV_FILE=/drill/drill.env CONTINGENCY_TAG=$TAG"
app() { on_drill "cd /src && $ENVS docker compose --env-file /drill/drill.env $*"; }
log() { echo "$*"; }

# A command on a volume of the clean host: vol NAME COMMAND
vol() { on_drill "docker run --rm --network none --user 0:0 -v ${P}_$1:/v --entrypoint sh $HELPER -c '$2'"; }
space() { on_drill "cd /src && $ENVS sh install/check-space.sh --env /drill/drill.env"; echo "(guard exit status $?)"; }
# Fill a volume until KB kilobytes are left free (0: completely).
# Fill only the small test file systems (under 1 GB): a failed setup leaves
# the ordinary volume, which is the whole Docker disk.
is_small() {
    [ "$(vol "$1" 'set -- $(df -Pk /v | tail -n 1); [ "$2" -lt 1048576 ] && echo yes' | tr -d '\r')" = yes ]
}
fill_to() {
    is_small "$1" || { echo "FAIL $1 is not a small test file system: not filled"; return 1; }
    vol "$1" "rm -f /v/FILL; set -- \$(df -Pk /v | tail -n 1); n=\$((\$4 - $2)); [ \$n -le 0 ] || fallocate -l \${n}K /v/FILL; set -- \$(df -Pk /v | tail -n 1); echo free: \$4 KB"
}
unfill() { vol "$1" 'rm -f /v/FILL; rm -rf /v/FILLDIR'; }
probe() { on_drill "cd /src && python3 $E/smtp_probe.py 127.0.0.1:2525 sender@sender.test ${1:-alice@client.test} ${2:-probe-$(date +%s%N)@sender.test}"; }
sink_count() { on_drill "curl -sf http://127.0.0.1:8025/api/v1/messages?limit=1 | python3 -c 'import json,sys; print(json.load(sys.stdin)[\"messages_count\"])'"; }
sink_clear() { on_drill "curl -sf -X DELETE http://127.0.0.1:8025/api/v1/messages >/dev/null"; }
queue_count() { app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r'; }
stored() { app exec -T imap doveadm -f tab mailbox status -u "$1" messages INBOX | tail -n 1 | tr -d '\r'; }
admin_step() {
    pre=""; case "$1" in *=*) pre=$1; shift ;; esac
    on_drill "cd /src && $ENVS $pre sh $E/admin-step.sh $*"
}
wait_queue_empty() {
    i=0; while [ "$(queue_count)" != 0 ] && [ "$i" -lt 120 ]; do
        app exec -T mta postqueue -f >/dev/null 2>&1; sleep 3; i=$((i + 3)); done
}

# A volume on its own ext4 file system: mkvol NAME SIZE_MB OWNER [INODES]
mkvol() {
    on_drill "set -e; mkdir -p /var/lib/docker/fill; f=/var/lib/docker/fill/$1.img
        for d in \$(losetup -j \$f | cut -d: -f1); do losetup -d \$d; done
        rm -f \$f
        truncate -s ${2}M \$f
        mkfs.ext4 -q -F -m 0 -E root_owner=$3 ${4:+-N $4} \$f
        dev=\$(losetup -f --show \$f)
        docker volume create --driver local --opt type=ext4 --opt device=\$dev \
            --label com.docker.compose.project=$P --label com.docker.compose.volume=$1 ${P}_$1 >/dev/null"
    vol "$1" 'rmdir /v/lost+found'
}

phase_setup() {
    log "=== setup: small volumes on their own file systems"
    app --profile later --profile test down -v >/dev/null 2>&1
    on_drill 'for d in $(losetup -a | grep /var/lib/docker/fill | cut -d: -f1); do losetup -d $d; done' 2>/dev/null
    mkvol config 32 9999:9999
    mkvol dkim-keys 16 9999:9999
    mkvol mail 64 5000:5001
    mkvol queue 256 0:0
    app up -d --wait >/dev/null 2>&1
    app --profile later up -d main >/dev/null 2>&1
    sleep 5
    app ps --format "'{{.Service}} {{.Status}}'"
    space
    log "probe: $(probe)"
}

phase_queue() {
    log "=== queue: the approach to full, full, recovery"
    sink_clear
    app stop main >/dev/null 2>&1
    for i in $(seq 1 20); do probe alice@client.test "queued-$i@sender.test" >/dev/null; done
    sleep 5
    log "main down, queued: $(queue_count)"
    app exec -T mta sh -c "'postqueue -j | sort | sha256sum'" > "$OUT/full-queue-before.sum"
    for left in 77000 38000 20000 9000; do
        log "--- the queue file system with $((left / 1024)) MB left: $(fill_to queue $left)"
        space
        log "probe: $(probe)"
    done
    log "--- completely full: $(fill_to queue 0)"
    space
    log "probe (port 25): $(probe)"
    log "queued now: $(queue_count) (20 before, + the probes accepted above)"
    log "--- main back while the queue is still full"
    app --profile later up -d main >/dev/null 2>&1
    sleep 5
    wait_queue_empty
    log "queue: $(queue_count); at main: $(sink_count)"
    log "--- recovery: the space freed"
    unfill queue
    space
    log "probe: $(probe)"
    wait_queue_empty
    log "queue: $(queue_count); at main: $(sink_count) (expected: 20 queued + every accepted probe)"
    app logs --since 10m mta 2>&1 | grep -iE 'insufficient|space|No space|warning' | sed 's/^/log: /' | tail -n 8
}

phase_mail() {
    log "=== mail: a full mail volume and the original message"
    sink_clear
    before=$(stored alice@client.test)
    log "alice stored before: $before; $(fill_to mail 0)"
    space
    log "probe to alice@client.test: $(probe alice@client.test mailfull-1@sender.test)"
    sleep 15
    log "at main: $(sink_count) (the original)"
    log "queue: $(queue_count)"
    app exec -T mta postqueue -j | tr -d '\r' | python3 -c 'import json,sys
for l in sys.stdin:
    m = json.loads(l)
    for r in m["recipients"]:
        print("queued for %s: %s" % (r["address"], r.get("delay_reason", "")))' 2>/dev/null || \
        app exec -T mta postqueue -p | sed 's/^/queue: /'
    log "alice stored while full: $(stored alice@client.test)"
    log "--- recovery"
    unfill mail
    wait_queue_empty
    log "queue: $(queue_count); alice stored: $(stored alice@client.test) (before: $before); at main: $(sink_count)"
    app logs --since 10m imap 2>&1 | grep -iE 'space|quota|error' | sed 's/^/log: /' | tail -n 6
}

phase_config() {
    log "=== config: a full config volume and an apply"
    # The password is set (a write to the state) before the volume fills.
    admin_step reapply >/dev/null
    vol config 'rm -f /v/settings.toml.tmp'
    s0=$(vol config 'sha256sum /v/mail.toml /v/settings.toml')
    log "$(fill_to config 0)"
    space
    log "add a mailbox while full: $(admin_step ADMIN_STEP_NO_RESET=1 add-mailbox client.test fullcheck full-test-pw-1)"
    log "the Status page while full: $(on_drill "cd /src && $ENVS sh -c '. prototype/tests/lib/stack.sh; . prototype/tests/lib/admin.sh; admin_login >/dev/null; admin_get /status >/dev/null; grep -o \"class=.message[^<]*<span[^<]*</span>[^<]*\" \$ADMIN_PAGE | head -n 2'")"
    s1=$(vol config 'sha256sum /v/mail.toml /v/settings.toml')
    [ "$s0" = "$s1" ] && log "PASS the state files are unchanged" || log "FAIL the state files changed"
    vol config 'ls /v' | tr '\n' ' ' | sed 's/^/config volume: /'; echo
    log "mail while config is full: $(probe bob@client.test configfull-1@sender.test)"
    log "--- recovery"
    unfill config
    log "add the mailbox again: $(admin_step add-mailbox client.test fullcheck full-test-pw-1)"
    log "remove it: $(admin_step delete-mailbox client.test fullcheck)"
}

phase_keys() {
    log "=== keys: a full keys volume and a new domain"
    s0=$(vol config 'sha256sum /v/mail.toml')
    log "$(fill_to dkim-keys 0)"
    log "add a domain while full: $(admin_step add-domain keysfull.test)"
    s1=$(vol config 'sha256sum /v/mail.toml')
    [ "$s0" = "$s1" ] && log "PASS the state is unchanged" || log "FAIL the state changed"
    vol dkim-keys 'ls -la /v/keysfull.test 2>&1 | head -5' | sed 's/^/key folder: /'
    log "--- recovery"
    unfill dkim-keys
    log "add the domain again: $(admin_step add-domain keysfull.test)"
    log "remove it: $(admin_step delete-domain keysfull.test)"
}

phase_inodes() {
    log "=== inodes: a queue file system with few inodes"
    app stop mta >/dev/null 2>&1
    app rm -f mta >/dev/null 2>&1
    on_drill "docker volume rm ${P}_queue" >/dev/null
    mkvol queue 256 0:0 2048
    app up -d --wait mta >/dev/null 2>&1
    sleep 5
    space
    log "probe: $(probe)"
    # Never fill a volume that is not the small test file system (a
    # failed setup leaves the ordinary volume, on the whole Docker disk).
    is_small queue || { log "FAIL the queue volume is not the small test file system: stopped"; return 1; }
    vol queue 'mkdir -p /v/FILLDIR; i=0; while touch /v/FILLDIR/f$i 2>/dev/null; do i=$((i+1)); done; rm -f /v/FILLDIR/f$((i-1)) /v/FILLDIR/f$((i-2)) /v/FILLDIR/f$((i-3)); df -Pi /v | tail -n 1 | awk "{print \"inodes free: \" \$4}"'
    space
    app stop main >/dev/null 2>&1
    for n in 1 2 3 4 5 6; do log "probe $n: $(probe alice@client.test inode-$n@sender.test)"; done
    log "queued: $(queue_count)"
    log "--- recovery"
    unfill queue
    app --profile later up -d main >/dev/null 2>&1; sleep 5
    space
    log "probe: $(probe)"
    wait_queue_empty
    log "queue: $(queue_count)"
}

phase_down() {
    app --profile later --profile test down -v >/dev/null 2>&1
    on_drill 'for d in $(losetup -a | grep /var/lib/docker/fill | cut -d: -f1); do losetup -d $d; done; rm -rf /var/lib/docker/fill' 2>/dev/null
    log "disk-full test removed"
}

[ "$#" -gt 0 ] || { sed -n '2,16p' "$0"; exit 64; }
for phase in "$@"; do
    case "$phase" in
        setup|queue|mail|config|keys|inodes|down) "phase_$phase" 2>&1 | tee "$OUT/full-$phase.txt" ;;
        *) echo "unknown phase $phase" >&2; exit 64 ;;
    esac
done
