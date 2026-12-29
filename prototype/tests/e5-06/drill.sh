#!/bin/sh
# shellcheck disable=SC2015,SC2016
# (SC2015: log always succeeds; SC2016: single-quoted commands run on the
#  clean host or in a container, and expand there.)
# drill.sh (ticket E5-06): the restore drill. The large state (20 domains, 1000
# mailboxes, stored mail, a 1000-message queue) is built on the local test
# stack (the "source host"), backed up with install/backup.sh, and restored with
# install/restore.sh on a clean host (Docker in Docker, its own engine and
# volumes: drill/compose.yaml) that has only the release images, the release
# files, the settings file and the backup.
#
#   sh prototype/tests/e5-06/drill.sh PHASE...       (from the repository root)
#
# Phases:
#   source   start the source test stack from empty volumes (the fixture state)
#   large    build the large state on it; main is left DOWN (the queue waits)
#   backup   record the key checksums, back up (encrypted)
#   clean    start the clean host, load the release images into it
#   restore  restore the latest backup on the clean host (main still down)
#   checks   keys byte-identical, state, passwords, stored mail, queue exactly
#            once (then main is started), DKIM against the published records
#   suite    a subset of the scenario suite on the restored appliance
#   cases    the refusals, a failed copy, the partial restores, a queue onto
#            another state (needs data/backups-small: a backup of the fixture
#            state, passphrase data/pass-small.txt)
#   race     applies while containers of an appliance image come and go
#            (finding E5-06-F1)
#   down     stop the clean host (deletes its engine's volumes)
# Results: prototype/tests/output/e5-06/<phase>.txt. Test values only: the
# passphrase and the mailbox passwords are throwaway test values.
set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
TAG=${CONTINGENCY_TAG:-0.0.0-local}
export CONTINGENCY_TAG="$TAG"
E=prototype/tests/e5-06
OUT=prototype/tests/output/e5-06
DATA=$OUT/data
mkdir -p "$OUT" "$DATA/backups"
# The data folder as the container runtime sees it (a Windows path on Git Bash).
DATA_ABS=$(cd "$DATA" && (pwd -W 2>/dev/null || pwd))

SRC="docker compose --env-file install/test.env -f compose.release.yaml -f compose.test-overlay.yaml --profile test"
HELPER="ghcr.io/antervel/contingencia/imap:$TAG"
SRC_PROJECT=contingencia-release

dc() { DRILL_DATA="$DATA_ABS" docker compose -f "$E/drill/compose.yaml" "$@"; }
on_drill() { dc exec -T host sh -c "$*"; }
DAPP_FILES="compose.release.yaml:compose.test-overlay.yaml:$E/compose.drill.yaml"
app() { on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES docker compose --env-file /drill/drill.env $*"; }

# Git Bash only: its curl is a Windows program, and with MSYS_NO_PATHCONV it
# gets host paths (/dev/null, /c/...) unconverted; convert them here.
if command -v cygpath >/dev/null 2>&1; then
    curl() {
        for a in "$@"; do
            shift
            case "$a" in
                /dev/null) a=NUL ;;
                /*) a=$(cygpath -m "$a") ;;
                *@/*) a="${a%%@*}@$(cygpath -m "${a#*@}")" ;;
            esac
            set -- "$@" "$a"
        done
        command curl "$@"
    }
fi

log() { echo "$*"; }
now() { date +%s; }
# Read a volume of the source host: src_vol VOLUME COMMAND
src_vol() {
    docker run --rm --network none --user 0:0 -v "${SRC_PROJECT}_$1:/v:ro" \
        --entrypoint sh "$HELPER" -c "$2"
}

# The deterministic test password of a large-state mailbox (throwaway).
pw_of() { echo "drill-pw-$1-$2"; }

# The admin interface of the source host, with the suite's helpers.
admin_setup() {
    COMPOSE=$SRC
    TESTS_TMP=$(pwd)/prototype/tests/output/tmp
    mkdir -p "$TESTS_TMP"
    ADMIN_URL=http://127.0.0.1:8080
    export COMPOSE TESTS_TMP ADMIN_URL
    . prototype/tests/lib/admin.sh
    admin_reset_password
    [ "$(admin_login)" = 303 ] || { log "admin login failed"; return 1; }
}

# Postfix queue size (messages) on the source.
src_queue() { $SRC exec -T mta sh -c 'postqueue -j 2>/dev/null | wc -l' | tr -d ' \r'; }
# Total stored messages (all mailboxes) on a stack: total_mail "COMPOSE"
total_mail() {
    $1 exec -T imap doveadm -f tab mailbox status -A messages INBOX 2>/dev/null \
        | awk '$1 !~ /@copies[.]invalid$/ && NR > 1 {s += $NF} END {print s + 0}'
}

latest_backup() { find "$DATA/backups" -maxdepth 1 -name 'contingency-backup-*' | sort | tail -n 1 | sed 's|.*/||'; }

phase_source() {
    log "=== source: the test stack from empty volumes"
    docker compose --env-file install/test.env -f compose.release.yaml down >/dev/null 2>&1
    $SRC down -v >/dev/null 2>&1
    $SRC up -d --wait >/dev/null 2>&1
    $SRC ps --format '{{.Service}} {{.Status}}'
}

phase_large() {
    log "=== large: 20 domains, 1000 mailboxes, stored mail, a 1000-message queue"
    admin_setup || return 1
    # A repair first (the re-apply of the Status page), in case an earlier
    # run left the appliance marked inconsistent; the phase can be run again.
    admin_form /status/reapply >/dev/null
    sed -n 's/.*\(Re-applied[^<]*\).*/\1/p; s/.*\(The re-apply did not[^<]*\).*/\1/p' "$ADMIN_PAGE" | head -n 1
    have=$(src_vol config 'sed -n "s/^domain = \"\(.*\)\"/\1/p" /v/mail.toml')
    t0=$(now)
    for i in $(seq -w 1 17); do
        d=big$i.test
        if printf '%s\n' "$have" | grep -qx "$d"; then continue; fi
        admin_form /domains/new "name=$d" >/dev/null
        r=$(admin_confirm)
        case "$r" in Done:*) ;; *) log "domain $d: $r"; return 1 ;; esac
    done
    t1=$(now)
    log "17 domains added (20 in all) in $((t1 - t0))s"
    # 996 mailboxes: 60 in each of big01..big16, 36 in big17 (+4 fixture = 1000).
    for i in $(seq -w 1 17); do
        d=big$i.test
        n=60; [ "$i" = 17 ] && n=36
        list="$TESTS_TMP/bulk-$d.txt"
        : > "$list"
        for u in $(seq -w 1 "$n"); do
            printf 'u%s,%s\n' "$u" "$(pw_of "u$u" "$d")" >> "$list"
        done
        token=$(admin_token)
        curl -s -b "$ADMIN_JAR" -c "$ADMIN_JAR" -o "$ADMIN_PAGE" \
            --data-urlencode "csrf=$token" --data-urlencode "domain=$d" \
            --data-urlencode "text@$list" "$ADMIN_URL/mailboxes/bulk" >/dev/null
        btoken=$(sed -n 's/.*name="token" value="\([^"]*\)".*/\1/p' "$ADMIN_PAGE" | head -n 1)
        [ -n "$btoken" ] || { log "no bulk preview for $d"; return 1; }
        admin_form /mailboxes/bulk/confirm "token=$btoken" "deletions=0" >/dev/null
        r=$(admin_result)
        case "$r" in Done:*) ;; *) log "bulk $d: $r"; return 1 ;; esac
    done
    rm -f "$TESTS_TMP"/bulk-*.txt
    t2=$(now)
    log "996 mailboxes added (1000 in all) in $((t2 - t1))s"
    src_vol config 'awk -F"\"" "/^domain = /{k++} /^local_part = /{m++} END {print \"state: \" k \" domains, \" m \" mailboxes\"}" /v/mail.toml'

    # The DKIM record of big01.test, "published" (the drill host's test DNS
    # answers it): a signature after the restore must verify against it.
    value=$(src_vol config 'grep "^v=DKIM1" /v/dns-output/big01.test.txt')
    {
        echo "# The DKIM record of big01.test as published before the backup (E5-06 drill)."
        echo "local=/big01.test/"
        echo "txt-record=backup._domainkey.big01.test,\"$value\""
    } > "$DATA/published-dns.conf"

    # Stored mail: 2000 messages of about 20 KB (originals to main, copies to
    # the mailboxes), injected in the mta (pickup: the copy rule applies).
    $SRC exec -T mta sh -c '
        head -c 15000 /dev/urandom | base64 > /tmp/body
        for i in $(seq 1 2000); do
            d=$(printf "big%02d.test" $((i % 16 + 1))); u=$(printf "u%02d" $((i % 60 + 1)))
            { printf "From: sender@sender.test\nTo: %s@%s\nSubject: drill mail %s\nMessage-ID: <drill-m-%s@sender.test>\n\n" "$u" "$d" "$i" "$i"
              cat /tmp/body; } | sendmail -f sender@sender.test "$u@$d"
        done'
    i=0; while [ "$(src_queue)" != 0 ] && [ "$i" -lt 600 ]; do sleep 5; i=$((i + 5)); done
    t3=$(now)
    log "2000 messages delivered (originals and copies) in $((t3 - t2))s; stored: $(total_mail "$SRC")"
    sh prototype/tests/lib/sink.sh clear >/dev/null 2>&1

    # The queue: main down, 1000 messages wait for it.
    $SRC stop main >/dev/null 2>&1
    $SRC exec -T mta sh -c '
        head -c 15000 /dev/urandom | base64 > /tmp/body
        for i in $(seq 1 1000); do
            d=$(printf "big%02d.test" $((i % 17 + 1))); u=$(printf "u%02d" $((i % 36 + 1)))
            { printf "From: sender@sender.test\nTo: %s@%s\nSubject: drill queued %s\nMessage-ID: <drill-q-%s@sender.test>\n\n" "$u" "$d" "$i" "$i"
              cat /tmp/body; } | sendmail -f sender@sender.test "$u@$d"
        done'
    i=0
    while [ "$i" -lt 600 ]; do
        active=$($SRC exec -T mta sh -c 'find /var/spool/postfix/incoming /var/spool/postfix/active /var/spool/postfix/maildrop -type f | wc -l' | tr -d ' \r')
        [ "$(src_queue)" = 1000 ] && [ "$active" = 0 ] && break
        sleep 5; i=$((i + 5))
    done
    t4=$(now)
    log "queue: $(src_queue) messages waiting for main (in $((t4 - t3))s); stored: $(total_mail "$SRC")"
    src_vol mail 'du -sh /v | cut -f1' | sed 's/^/mail volume: /'
    src_vol queue 'du -sh /v | cut -f1' | sed 's/^/queue volume: /'
    src_vol queue 'echo "queue files and folders (inodes): $(find /v | wc -l)"'
    src_vol mail 'echo "mail files and folders (inodes): $(find /v | wc -l)"'
}

phase_backup() {
    log "=== backup (encrypted; main down, 1000 queued)"
    [ -s "$DATA/pass.txt" ] || printf 'drill-test-passphrase-not-a-secret\n' > "$DATA/pass.txt"
    src_vol dkim-keys 'cd /v && find . -type f | sort | xargs sha256sum' > "$OUT/keys-before.txt"
    log "key files before: $(wc -l < "$OUT/keys-before.txt")"
    total_mail "$SRC" > "$OUT/source-mail-total.txt"
    src_queue > "$OUT/source-queue.txt"
    log "source: $(cat "$OUT/source-mail-total.txt") stored messages, $(cat "$OUT/source-queue.txt") queued"
    t0=$(now)
    sh install/backup.sh --env install/test.env --dest "$DATA/backups" --encrypt "$DATA/pass.txt" || return 1
    log "backup took $(($(now) - t0))s"
    b="$DATA/backups/$(latest_backup)"
    du -sh "$b" | awk '{print "backup size: " $1}'
    grep -E '^(domains|queue.files|part\..*\.(bytes|files)|window\.[a-z_]*|seconds)=' "$b/MANIFEST"
}

phase_clean() {
    log "=== clean host: a new engine, the release images loaded"
    dc down -v >/dev/null 2>&1
    dc up -d --build host >/dev/null || return 1
    until on_drill "docker info >/dev/null 2>&1"; do sleep 1; done
    t0=$(now)
    for img in admin imap dkim mta; do
        docker save "ghcr.io/antervel/contingencia/$img:$TAG" | dc exec -T host docker load -q >/dev/null || return 1
    done
    wm=$(sed -n 's/^ *image: \(roundcube\/roundcubemail@sha256:[0-9a-f]*\)/\1/p' compose.release.yaml)
    # The webmail image is pinned by digest, which a loaded image does not
    # carry: the clean host pulls it, as a real one would.
    on_drill "docker pull -q $wm" >/dev/null || return 1
    for img in axllent/mailpit:v1.21.8 contingencia-release-dns:latest contingencia-release-verify:latest; do
        docker save "$img" | dc exec -T host docker load -q >/dev/null || return 1
    done
    log "release images loaded in $(($(now) - t0))s (on a real host: the pull of the release)"
    # The settings of the test stack, with the values of THIS host: the release,
    # and the group of its Docker socket (read as the installer reads it).
    gid=$(on_drill "stat -c %g /var/run/docker.sock" | tr -d '\r')
    { grep -v '^DOCKER_GID=' install/test.env; echo "DOCKER_GID=$gid"; echo "CONTINGENCY_TAG=$TAG"; } > "$DATA/drill.env"
    log "DOCKER_GID of the clean host: $gid"
    on_drill "docker volume ls -q | wc -l" | sed 's/^/volumes on the clean host: /'
}

phase_restore() {
    b=$(latest_backup)
    log "=== restore of $b on the clean host"
    t0=$(now)
    on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES sh install/restore.sh --env /drill/drill.env --from /drill/backups/$b --decrypt /drill/pass.txt" || return 1
    log "restore took $(($(now) - t0))s"
    app ps --format "'{{.Service}} {{.Status}}'"
}

drill_vol() { on_drill "docker run --rm --network none --user 0:0 -v ${SRC_PROJECT}_$1:/v:ro --entrypoint sh $HELPER -c '$2'"; }

phase_checks() {
    log "=== checks on the restored appliance"
    drill_vol dkim-keys 'cd /v && find . -type f | sort | xargs sha256sum' > "$OUT/keys-after.txt"
    if diff "$OUT/keys-before.txt" "$OUT/keys-after.txt" >/dev/null; then
        log "PASS keys byte-identical ($(wc -l < "$OUT/keys-after.txt") files)"
    else
        log "FAIL keys differ"; diff "$OUT/keys-before.txt" "$OUT/keys-after.txt"
    fi
    drill_vol config 'awk -F"\"" "/^domain = /{k++} /^local_part = /{m++} END {print k \" domains, \" m \" mailboxes\"}" /v/mail.toml' | sed 's/^/state: /'
    fails=0
    for spec in big01.test:u01 big09.test:u33 big17.test:u36 big16.test:u60; do
        d=${spec%%:*}; u=${spec#*:}
        if app exec -T imap doveadm auth test "$u@$d" "$(pw_of "$u" "$d")" >/dev/null 2>&1; then :; else fails=$((fails + 1)); log "FAIL password of $u@$d"; fi
    done
    if app exec -T imap doveadm auth test u01@big01.test wrong-password >/dev/null 2>&1; then fails=$((fails + 1)); log "FAIL a wrong password is accepted"; fi
    [ "$fails" = 0 ] && log "PASS passwords (4 mailboxes; a wrong one refused)"
    after=$(app exec -T imap doveadm -f tab mailbox status -A messages INBOX 2>/dev/null | awk '$1 !~ /@copies[.]invalid$/ && NR > 1 {s += $NF} END {print s + 0}')
    before=$(cat "$OUT/source-mail-total.txt")
    [ "$after" = "$before" ] && log "PASS stored mail: $after messages (source: $before)" || log "FAIL stored mail: $after (source: $before)"
    corrupt=$(app logs imap 2>&1 | grep -ci 'corrupt' || true)
    log "imap log lines about corrupted indexes: $corrupt"

    # The queue: waiting, then exactly once at main.
    q=$(app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r')
    log "queue after the restore (main down): $q (source: $(cat "$OUT/source-queue.txt"))"
    t0=$(now)
    app --profile later up -d main >/dev/null 2>&1
    on_drill 'i=0; until curl -sf http://127.0.0.1:8025/api/v1/messages >/dev/null; do sleep 1; i=$((i+1)); [ $i -gt 60 ] && break; done'
    app exec -T mta postqueue -f >/dev/null 2>&1
    i=0
    while [ "$i" -lt 600 ]; do
        q=$(app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r')
        [ "$q" = 0 ] && break
        sleep 5; i=$((i + 5)); app exec -T mta postqueue -f >/dev/null 2>&1
    done
    log "queue empty after $(($(now) - t0))s"
    on_drill 'python3 - <<EOF
import json, urllib.request, collections
ids = []
start = 0
while True:
    d = json.load(urllib.request.urlopen("http://127.0.0.1:8025/api/v1/messages?limit=500&start=%d" % start))
    ids += [m["MessageID"] for m in d["messages"]]
    start += len(d["messages"])
    if not d["messages"] or start >= d["messages_count"]:
        break
c = collections.Counter(ids)
q = [i for i in c if i.startswith("drill-q-")]
want = set("drill-q-%d@sender.test" % n for n in range(1, 1001))
print("sink: %d messages, %d distinct queued ids, duplicates %d, missing %d, other %d" % (
    len(ids), len(q), sum(v - 1 for v in c.values() if v > 1), len(want - set(q)), len(ids) - sum(c[i] for i in q)))
print("PASS queue delivered exactly once" if len(ids) == 1000 and set(q) == want and max(c.values()) == 1 else "FAIL queue not delivered exactly once")
EOF'

    # DKIM: a message from a fixture domain and one from a domain created by the
    # admin service, checked against the records published before the backup.
    app --profile test up -d dns verify >/dev/null 2>&1
    on_drill 'curl -sf -X DELETE http://127.0.0.1:8025/api/v1/messages >/dev/null'
    # Two sends from one client: the submission port takes one message a second
    # per client (ticket E1-08), hence the pause between them.
    pw=$(pw_of u01 big01.test)
    on_drill "cd /src && python3 prototype/tests/lib/smtp_send.py --server 127.0.0.1:5587 --from alice@client.test --to friend@outside.test --subject 'E5-06 drill alice' --body 'after the restore' --auth-user alice@client.test --auth-pass alice-pass >/dev/null && sleep 2 && python3 prototype/tests/lib/smtp_send.py --server 127.0.0.1:5587 --from u01@big01.test --to friend@outside.test --subject 'E5-06 drill big01' --body 'after the restore' --auth-user u01@big01.test --auth-pass '$pw' >/dev/null"
    sleep 8
    for n in 1 2; do
        on_drill "id=\$(curl -sf 'http://127.0.0.1:8025/api/v1/messages?limit=5' | python3 -c 'import json,sys; print(json.load(sys.stdin)[\"messages\"][$n-1][\"ID\"])'); curl -sf http://127.0.0.1:8025/api/v1/message/\$id/raw > /tmp/m$n.eml; grep -m1 '^From:' /tmp/m$n.eml; cd /src && COMPOSE_FILE=$DAPP_FILES docker compose --env-file /drill/drill.env --profile test exec -T verify python3 /verify/verify_msg.py - < /tmp/m$n.eml | tail -n 3"
    done
}

phase_suite() {
    log "=== a subset of the scenario suite on the restored appliance"
    app --profile later up -d main >/dev/null 2>&1
    for s in 01 04 05 12 14 15 21 25 71 72 76 85; do
        f=$(ls prototype/tests/scenarios/${s}_*.sh)
        on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES STACK_ENV_FILE=/drill/drill.env sh $f" 2>&1 | grep -E '^(PASS|FAIL)' || log "FAIL $f produced no result"
    done
}

# Finding E5-06-F1: a container made from an appliance image (the backup
# helper) carries the image's Compose labels, and the admin service took it for
# the service: every apply failed while one existed. Here, helpers start every
# second while three changes are applied.
phase_race() {
    log "=== applies while containers of the imap image come and go"
    on_drill "nohup sh -c 'for i in \$(seq 1 120); do docker run --rm --network none --entrypoint true $HELPER >/dev/null 2>&1; sleep 1; done' >/dev/null 2>&1 &"
    for n in 1 2 3; do
        r=$(on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES STACK_ENV_FILE=/drill/drill.env sh $E/admin-step.sh add-mailbox client.test race$n race-test-pw-$n")
        case "$r" in Done:*) log "PASS add race$n: $r" ;; *) log "FAIL add race$n: $r" ;; esac
        r=$(on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES STACK_ENV_FILE=/drill/drill.env sh $E/admin-step.sh delete-mailbox client.test race$n")
        case "$r" in Done:*) log "PASS delete race$n: $r" ;; *) log "FAIL delete race$n: $r" ;; esac
    done
}

# On the clean host: run a script of the installation folder (install/*.sh)
# with the drill's settings: inst ENV... -- SCRIPT ARGS...
inst() { on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES $*"; }
step() { on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES STACK_ENV_FILE=/drill/drill.env sh $E/admin-step.sh $*"; }
probe() { on_drill "cd /src && python3 $E/smtp_probe.py 127.0.0.1:2525 sender@sender.test $1 $2"; }
dq() { app exec -T mta sh -c "'postqueue -j | wc -l'" | tr -d ' \r'; }
dstored() { app exec -T imap doveadm -f tab mailbox status -A messages INBOX 2>/dev/null | awk '$1 !~ /@copies[.]invalid$/ && NR > 1 {s += $NF} END {print s + 0}'; }
expect_rc() {
    want=$1; shift; what=$1; shift
    out=$("$@" 2>&1); rc=$?
    if [ "$rc" = "$want" ]; then log "PASS $what (exit $rc): $(printf '%s\n' "$out" | grep -E 'refused|NEWER|release|still holds|configuration other|FAILED|failing|DAMAGED|WARNING|would' | head -n 2 | tr '\n' ' ')"
    else log "FAIL $what (exit $rc, wanted $want)"; printf '%s\n' "$out" | tail -n 5; fi
}

phase_cases() {
    log "=== the refusals, the failure handling and the partial restores (clean host)"
    B=/drill/backups/$(latest_backup)
    R="sh install/restore.sh --env /drill/drill.env --decrypt /drill/pass.txt"

    log "--- backup.sh refuses the keys unencrypted"
    expect_rc 2 "no --encrypt" inst "sh install/backup.sh --env /drill/drill.env --dest /drill/case-backups"
    log "--- a failed copy: the stopped services are started again"
    for part in mail queue; do
        expect_rc 1 "copy of $part failed on purpose" inst "BACKUP_TEST_FAIL=$part sh install/backup.sh --env /drill/drill.env --dest /drill/case-backups --encrypt /drill/pass.txt"
        st=$(app ps --format "'{{.Service}}={{.State}}'" | tr '\r\n' '  ')
        for s in imap mta webmail; do
            case " $st " in *" $s=running "*) ;; *) log "FAIL $s is not running after the failed copy: $st" ;; esac
        done
        log "after the failed $part copy: $st"
    done

    log "--- releases"
    on_drill "docker tag $HELPER ghcr.io/antervel/contingencia/imap:0.0.1-local; docker tag $HELPER ghcr.io/antervel/contingencia/imap:0.0.0-alpha"
    expect_rc 2 "a backup of an older release" inst "CONTINGENCY_TAG=0.0.1-local $R --from $B --target same --replace --dry-run"
    expect_rc 0 "an older release with --allow-version-mismatch (dry run)" inst "CONTINGENCY_TAG=0.0.1-local $R --from $B --target same --replace --allow-version-mismatch --dry-run"
    expect_rc 2 "a backup of a NEWER release, even with the option" inst "CONTINGENCY_TAG=0.0.0-alpha $R --from $B --target same --replace --allow-version-mismatch --dry-run"

    log "--- a damaged backup and a wrong passphrase"
    on_drill "rm -rf /drill/damaged && cp -r $B /drill/damaged && printf x >> /drill/damaged/queue.tar.gpg"
    expect_rc 2 "a damaged archive" inst "$R --from /drill/damaged --verify-only"
    on_drill "printf 'wrong-test-passphrase\n' > /drill/wrong.txt"
    expect_rc 2 "a wrong passphrase" inst "sh install/restore.sh --env /drill/drill.env --decrypt /drill/wrong.txt --from $B --verify-only"

    log "--- a clean-host restore onto an installation in use"
    expect_rc 2 "--target clean on a used host" inst "$R --from $B --dry-run"
    expect_rc 2 "--target same without --replace" inst "$R --from $B --target same --dry-run"

    log "--- a queue restored onto a queue that still holds messages"
    app stop main >/dev/null 2>&1
    for n in 1 2 3; do probe alice@client.test "held-$n@sender.test" >/dev/null; done
    sleep 3
    log "queued on the host: $(dq)"
    expect_rc 2 "restore of the queue onto a queue with messages" inst "$R --from $B --parts queue --target same --replace"

    log "--- partial: config and keys only (the mail volume is lost)"
    app --profile later --profile test down -v >/dev/null 2>&1
    t0=$(now)
    expect_rc 0 "restore of config and keys onto a clean host" inst "$R --from $B --parts config,keys"
    log "took $(($(now) - t0))s; stored mail: $(dstored); queue: $(dq)"
    app --profile later up -d main >/dev/null 2>&1; sleep 3
    on_drill 'curl -sf -X DELETE http://127.0.0.1:8025/api/v1/messages >/dev/null'
    log "probe to u01@big01.test: $(probe u01@big01.test partial-1@sender.test)"
    sleep 8
    log "after the probe: stored $(dstored) (the mailbox folder is created at the first copy)"
    step reapply | sed 's/^/re-apply: /'
    if app exec -T imap doveadm auth test u01@big01.test "$(pw_of u01 big01.test)" >/dev/null 2>&1; then log "PASS the password works"; else log "FAIL the password"; fi

    log "--- partial: mail only, onto the installation"
    expect_rc 0 "restore of mail onto the installation" inst "$R --from $B --parts mail --target same --replace --safety-dir /drill/safety"
    log "stored mail: $(dstored) (backup: 3000; the probe's copy is in the safety copy)"

    log "--- partial: an older config onto newer mail (a mailbox the state does not have)"
    step add-mailbox big01.test orphan1 orphan-test-pw-1 | sed 's/^/add orphan1: /'
    probe orphan1@big01.test orphan-1@sender.test >/dev/null; sleep 8
    expect_rc 0 "restore of the older config and keys" inst "$R --from $B --parts config,keys --target same --replace --safety-dir /drill/safety"
    app exec -T imap list-mailboxes 2>/dev/null | grep -c orphan1 | sed 's/^/orphan1 mail folder still present (count): /'
    on_drill "cd /src && COMPOSE_FILE=$DAPP_FILES STACK_ENV_FILE=/drill/drill.env sh -c '. prototype/tests/lib/stack.sh; . prototype/tests/lib/admin.sh; admin_reset_password; admin_login >/dev/null; admin_get /status >/dev/null; grep -io \"orphan[^<]*\" \$ADMIN_PAGE | head -n 3'" | sed 's/^/status page: /'

    log "--- a queue restored onto another state"
    S=/drill/backups-small/$(on_drill "ls /drill/backups-small | tail -n 1" | tr -d '\r')
    expect_rc 0 "restore of another state (config and keys of a small backup)" inst "sh install/restore.sh --env /drill/drill.env --decrypt /drill/pass-small.txt --from $S --parts config,keys --target same --replace --safety-dir /drill/safety"
    expect_rc 2 "the large backup's queue onto that state" inst "$R --from $B --parts queue --target same --replace"
    app stop main >/dev/null 2>&1
    expect_rc 0 "the same with --allow-state-mismatch (main down)" inst "$R --from $B --parts queue --target same --replace --allow-state-mismatch --safety-dir /drill/safety"
    app exec -T mta postqueue -f >/dev/null 2>&1; sleep 20
    log "queue: $(dq); where its messages would go now:"
    app exec -T mta postqueue -p | tr -d '\r' | sed -n 's/^ *(\(.*\))$/\1/p' | cut -c1-110 | sort | uniq -c | sort -rn | head -n 4
    app exec -T mta postsuper -d ALL >/dev/null 2>&1
    log "queue deleted (test only): $(dq)"
}

phase_down() { dc down -v >/dev/null 2>&1; log "clean host removed"; }

[ "$#" -gt 0 ] || { sed -n '2,25p' "$0"; exit 64; }
for phase in "$@"; do
    case "$phase" in
        source|large|backup|clean|restore|checks|suite|race|cases|down)
            "phase_$phase" 2>&1 | tee "$OUT/$phase.txt" ;;
        *) echo "unknown phase $phase" >&2; exit 64 ;;
    esac
done
