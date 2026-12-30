#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run on the test host.)
#
# releases.sh (ticket E5-09, test only): the offline install, the bundle
# loader, upgrades (under mail traffic) and rollbacks, on a test host with
# NO network at all (docker run --network none: no registry, no internet).
# The test releases come from builder.sh (in prototype/tests/output/e5-09/
# work/releases/).
#
#   sh prototype/tests/e5-09/releases.sh [phase...]
#     bundle    the loader's refusals (damaged, truncated, another digest)
#     offline   a clean install of 0.1.0 from its bundle only, verified
#     upgrade   the refusals, 0.1.0 -> 0.2.0 under traffic, the rollbacks
#     failures  upgrades that fail (health, migration, verification), each
#               rolled back
#     minor     0.2.0 -> 0.3.0 (the webmail only)
#   (default: all, in that order, on one host). KEEP=1 keeps the host;
#   REUSE=1 continues on the kept host.
#
# Results: prototype/tests/output/e5-09/cases.md and cases/*.txt.
set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
OUT=prototype/tests/output/e5-09
W=$OUT/work
mkdir -p "$OUT/cases"
REPO=$(pwd -W 2>/dev/null || pwd)
IMG=contingency-e506-host:28.3.3-bundled
HOST=contingency-e509-host
TABLE=$OUT/cases.md
on() { docker exec -i "$HOST" sh -c "$*"; }
ENVF=/etc/contingency/.env
K1=/opt/contingency-0.1.0
K2=/opt/contingency-0.2.0
K3=/opt/contingency-0.3.0
dc() { echo "cd $1 && docker compose --env-file $ENVF -f compose.release.yaml"; }
ADM="export COMPOSE='docker compose --env-file $ENVF -f compose.release.yaml' TESTS_TMP=/tmp ADMIN_URL=http://127.0.0.1:8080 ADMIN_PASSWORD=e509-admin-pass-1 && . /src/prototype/tests/lib/admin.sh &&"
# A helper container on the host that reads a volume (the imap image of the
# running appliance).
HELPV="docker run --rm --network none --user 0:0 --entrypoint sh"
PASSES=0
FAILS=0

case_run() { # NAME WANT_RC PATTERN COMMAND
    name=$1; want=$2; pat=$3; shift 3
    t0=$(date +%s)
    out=$(on "$*" 2>&1); rc=$?
    printf '%s\n' "$out" > "$OUT/cases/$name.txt"
    line=$(printf '%s\n' "$out" | grep -E -m 1 -- "$pat" | tr -s ' ' | cut -c1-170 | sed 's/|/\\|/g')
    if [ "$rc" = "$want" ] && [ -n "$line" ]; then r=PASS; PASSES=$((PASSES + 1)); else r=FAIL; FAILS=$((FAILS + 1)); fi
    echo "| $name | $want | $rc | $r | $(( $(date +%s) - t0 ))s | ${line:-(no line matched: $pat)} |" >> "$TABLE"
    echo "$r $name: exit $rc (wanted $want): ${line:-no match for $pat}"
}
check() { # NAME PATTERN COMMAND: exit code ignored; PASS when a line matches
    name=$1; pat=$2; shift 2
    out=$(on "$*" 2>&1)
    printf '%s\n' "$out" > "$OUT/cases/$name.txt"
    line=$(printf '%s\n' "$out" | grep -E -m 1 -- "$pat" | tr -s ' ' | cut -c1-170 | sed 's/|/\\|/g')
    if [ -n "$line" ]; then r=PASS; PASSES=$((PASSES + 1)); else r=FAIL; FAILS=$((FAILS + 1)); fi
    echo "| $name | | | $r | | ${line:-(no line matched: $pat)} |" >> "$TABLE"
    echo "$r $name: ${line:-no match for $pat}"
}

host_new() {
    docker rm -f "$HOST" >/dev/null 2>&1
    docker run -d --privileged --network none --name "$HOST" --hostname kit-host -e DOCKER_TLS_CERTDIR= \
        -v "$REPO:/src:ro" -v "$REPO/$W/releases:/releases:ro" "$IMG" >/dev/null || exit 1
    on 'i=0; until docker info >/dev/null 2>&1 || [ $i -gt 60 ]; do sleep 1; i=$((i+1)); done'
    on "KIT_TAG=0.1.0 sh /src/prototype/tests/e5-08/host-setup.sh >/dev/null && rm -rf /opt/contingency"
    for v in 0.1.0 0.2.0 0.3.0 0.2.90 0.2.91 0.2.92; do
        on "tar -xf /releases/$v/contingency-$v.bundle -C /opt"
    done
    on "mkdir -p /backups && cp /src/prototype/tests/e5-09/traffic.sh /usr/local/bin/traffic.sh"
}

# The mail of the mailbox: every Message-ID of the traffic, and per run the
# accepted, the copies, the duplicates, the missing ones; the refusal window.
count() { # RUN KIT
    # A copy deferred by the mailbox server (on the laptop, Dovecot pauses
    # new processes when Docker Desktop's VM clock steps back, about every
    # 30 s) waits in the queue for Postfix's retry: retry it now, then count.
    on "c=\$(docker ps -q --filter label=com.docker.compose.service=mta | head -n 1); [ -z \"\$c\" ] || docker exec \$c postqueue -f" >/dev/null 2>&1
    sleep 8
    on "cd $2 && docker compose --env-file $ENVF -f compose.release.yaml exec -T imap doveadm fetch -u alice@client.test hdr.message-id mailbox INBOX" \
        2>/dev/null | sed -n 's/.*<\([^@]*\)@traffic.test>.*/\1/p' > "$W/mail-ids.txt"
    on "cat /tmp/traffic-$1/log" > "$W/traffic-$1.log" 2>/dev/null
    awk -v run="$1" '
        FILENAME == ARGV[1] { if (index($1, run "-") == 1) { copies[$1]++ } next }
        $2 == "ok" { ok[$1] = 1; n_ok++ }
        $2 == "refused" { n_ref++; if (first == "") first = $3; last = $3 }
        END {
            for (id in ok) { if (!(id in copies)) missing++ }
            for (id in copies) { total += copies[id]; if (copies[id] > 1) dup++; if (!(id in ok)) extra++ }
            w = (first == "" ? 0 : last - first + 1)
            printf "run %s: accepted %d, refused attempts %d, refusal window %.1f s, copies in the mailbox %d, missing %d, duplicated %d, unexpected %d\n", run, n_ok, n_ref + 0, w, total + 0, missing + 0, dup + 0, extra + 0
        }' "$W/mail-ids.txt" "$W/traffic-$1.log"
}
traffic_start() { docker exec -d "$HOST" sh /usr/local/bin/traffic.sh "$1" "/tmp/traffic-$1"; }
traffic_stop() {
    on "touch /tmp/traffic-$1/stop; i=0; until [ -e /tmp/traffic-$1/finished ] || [ \$i -gt 120 ]; do sleep 1; i=\$((i+1)); done"
    sleep 5   # the last copies reach the mailbox
}
count_case() { # NAME RUN KIT WANT_MISSING (a number, or "any")
    line=$(count "$2" "$3")
    printf '%s\n' "$line" > "$OUT/cases/$1.txt"
    miss=$(printf '%s' "$line" | sed -n 's/.*missing \([0-9]*\).*/\1/p')
    dup=$(printf '%s' "$line" | sed -n 's/.*duplicated \([0-9]*\).*/\1/p')
    if [ "$dup" = 0 ] && { [ "$4" = any ] || [ "$miss" = "$4" ]; }; then r=PASS; PASSES=$((PASSES + 1)); else r=FAIL; FAILS=$((FAILS + 1)); fi
    echo "| $1 | | | $r | | $line |" >> "$TABLE"
    echo "$r $1: $line"
}
# The state the upgrade must keep: the signing keys, the settings (without
# the schema lines), the domains and mailboxes, the volume list.
snapshot() { # KIT FILE
    on "cd $1 && img=\$(docker compose --env-file $ENVF -f compose.release.yaml config --images | grep /imap@) && p=\$(sed -n 's/^COMPOSE_PROJECT_NAME=//p' $ENVF) &&
        $HELPV -v \${p}_dkim-keys:/k:ro -v \${p}_config:/c:ro \$img -c 'cd /k && find . -type f | sort | xargs sha256sum; grep -v -e ^schema_version -e ^site_note -e \"^# rewritten\" /c/settings.toml | sha256sum; sha256sum /c/mail.toml' &&
        docker volume ls -q | grep \"^\${p}_\" | sort" > "$W/$2"
}
latest_backup() { on 'ls -1dt /backups/contingency-backup-* | head -n 1'; }

phase_bundle() {
    echo "=== bundle: the loader's refusals"
    B=/releases/0.1.0/contingency-0.1.0.bundle
    case_run bundle-check 0 '^CHECKED' "sh $K1/install/bundle/load-bundle.sh --check $B"
    case_run bundle-damaged 1 'REFUSED: .* does not match its checksum in' \
        "mkdir -p /tmp/bd && cp $B $B.sha256 /tmp/bd/ && f=/tmp/bd/contingency-0.1.0.bundle && s=\$(( \$(stat -c %s \$f) / 2 )) && printf 'X' | dd of=\$f bs=1 seek=\$s conv=notrunc 2>/dev/null && sh $K1/install/bundle/load-bundle.sh --check \$f"
    case_run bundle-damaged-inside 1 'REFUSED: a file of the bundle does not match its checksum' \
        "rm -f /tmp/bd/contingency-0.1.0.bundle.sha256 && sh $K1/install/bundle/load-bundle.sh --check /tmp/bd/contingency-0.1.0.bundle"
    case_run bundle-truncated 1 'REFUSED: .*(cannot be unpacked|does not match|incomplete)' \
        "head -c 100000000 $B > /tmp/bd/short.bundle && sh $K1/install/bundle/load-bundle.sh --check /tmp/bd/short.bundle"
    # Another digest in the manifest (the checksums made to match it): the
    # bundle does not hold that image, the engine refuses it.
    other=$(on "sed -n 's/^image.admin=.*@//p' /opt/contingency-0.2.0/release-manifest.txt")
    case_run bundle-other-digest 1 'REFUSED: the bundle does not hold antervel/contingencia/admin at the digest' \
        "rm -rf /tmp/bm && cp -r $K1 /tmp/bm && sed -i 's/^\(image.admin=.*@\).*/\1$other/' /tmp/bm/release-manifest.txt && cd /tmp/bm && find . -type f ! -name SHA256SUMS | sed 's|^./||' | LC_ALL=C sort | while read -r f; do sha256sum \"\$f\"; done > SHA256SUMS && sh $K1/install/bundle/load-bundle.sh /tmp/bm"
    check bundle-nothing-of-other-digest '^none$' "docker images -q --filter reference='127.0.0.1:47500/antervel/contingencia/admin' | grep -q . && echo some || echo none"
    on "rm -rf /tmp/bd /tmp/bm"
}

phase_offline() {
    echo "=== offline: a clean install from the bundle only"
    case_run offline-no-network 1 'no route' "if wget -q -T 5 -O /dev/null https://ghcr.io/v2/ 2>/dev/null; then echo 'the registry is reachable'; exit 0; else echo 'no route to the registry or the internet (docker run --network none)'; ip route; exit 1; fi"
    case_run offline-preflight 0 '^READY' "cd $K1 && sh install/preflight.sh --env $ENVF --no-outside --bundle $K1"
    case_run offline-install 0 'Step 7 of 7' "cd $K1 && sh install/install.sh --env $ENVF --bundle $K1 --no-outside"
    check offline-mirror-added '^CONTINGENCY_IMAGE_MIRROR=127.0.0.1:47500' "cat $ENVF"
    check offline-images-by-digest '127.0.0.1:47500/antervel/contingencia/admin@sha256' "docker inspect -f '{{.Config.Image}}' \$(docker ps -q)"
    case_run offline-verify 0 'THE INSTALLATION WORKS' "cd $K1 && sh install/verify-install.sh --env $ENVF"
    # The first-run setup: the administrator, a domain, two mailboxes.
    on "cd $K1 && $ADM admin_reset_password && admin_login >/dev/null && admin_form /domains/new name=client.test >/dev/null && admin_confirm >/dev/null && admin_form /mailboxes/add domain=client.test local_part=alice password=e509-alice-pass-1 password2=e509-alice-pass-1 >/dev/null && admin_confirm >/dev/null && admin_form /mailboxes/add domain=client.test local_part=bob password=e509-bob-pass-1 password2=e509-bob-pass-1 >/dev/null && admin_confirm >/dev/null" > "$OUT/cases/offline-setup.txt" 2>&1
    case_run offline-verify-domain 0 'THE INSTALLATION WORKS' "cd $K1 && sh install/verify-install.sh --env $ENVF"
    traffic_start seed; sleep 12; traffic_stop seed
    count_case offline-mail seed "$K1" 0
}

phase_upgrade() {
    echo "=== upgrade: refusals"
    case_run up-skip-level 3 'release 0.3.0 can be installed over 0.2.0 or later.*|upgrade to release 0.2.0 first' \
        "sh $K3/install/upgrade.sh --env $ENVF --backup-dir /backups --bundle $K3"
    case_run up-no-backup 3 'no complete backup of release 0.1.0' "sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups --bundle $K2"
    case_run up-no-check-alone 3 'also needs --i-have-no-backup' "sh $K2/install/upgrade.sh --env $ENVF --no-backup-check --bundle $K2"
    case_run up-backup 0 'contingency-backup' "cd $K1 && sh install/backup.sh --env $ENVF --dest /backups --allow-unencrypted-keys && ls -d /backups/contingency-backup-*"
    case_run up-old-backup 3 'no complete backup of release 0.1.0 younger than 60 minutes' \
        "rm -rf /backups-old && mkdir /backups-old && cp -a /backups/contingency-backup-* /backups-old/ && touch -d @\$(( \$(date +%s) - 7200 )) /backups-old/*/MANIFEST && sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups-old --bundle $K2"
    on "docker ps -q --no-trunc | sort" > "$W/ctr-before-dry.txt"
    case_run up-dry-run 0 'DRY RUN' "sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups --bundle $K2 --dry-run"
    on "docker ps -q --no-trunc | sort" > "$W/ctr-after-dry.txt"
    check up-dry-run-changed-nothing '^unchanged' "grep -q '^CONTINGENCY_TAG=0.1.0' $ENVF && echo '$(cmp -s "$W/ctr-before-dry.txt" "$W/ctr-after-dry.txt" && echo same)' | grep -q same && echo 'unchanged: the same containers, CONTINGENCY_TAG=0.1.0'"

    echo "=== upgrade 0.1.0 -> 0.2.0 under traffic"
    snapshot "$K1" snap-0.1.0.txt
    on "docker images --digests --format '{{.Repository}}@{{.Digest}}' | grep 47500 | sort" > "$W/images-0.1.0.txt"
    traffic_start up1; sleep 15
    case_run up-0.2.0 0 '^.* UPGRADED from release 0.1.0 to release 0.2.0' \
        "sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups --bundle $K2 --timeout 240 --report /tmp/up-0.2.0.report"
    sleep 15; traffic_stop up1
    count_case up-traffic up1 "$K2" 0
    check up-window 'stopped for [0-9]+ s' "cat /tmp/up-0.2.0.report"
    check up-migrated 'admin: .*migrated to the schema of this release' "cat /tmp/up-0.2.0.report"
    check up-schema-2 '^schema_version = 2$' "img=\$($(dc $K2) config --images | grep /imap@) && $HELPV -v contingency_config:/c:ro \$img -c 'cat /c/settings.toml'"
    check up-safety-copy 'schema-1-.*/settings.toml.*schema_version = 1' "img=\$($(dc $K2) config --images | grep /imap@) && $HELPV -v contingency_config:/c:ro \$img -c 'for f in /c/migration-safety/*/settings.toml; do echo \"\$f: \$(grep ^schema_version \$f)\"; done'"
    snapshot "$K2" snap-0.2.0.txt
    if cmp -s "$W/snap-0.1.0.txt" "$W/snap-0.2.0.txt"; then
        echo "| up-kept-keys-settings-mail-volumes | | | PASS | | the signing keys, the settings (but the schema), mail.toml and the volume list are unchanged |" >> "$TABLE"; PASSES=$((PASSES + 1))
    else
        echo "| up-kept-keys-settings-mail-volumes | | | FAIL | | the snapshot differs |" >> "$TABLE"; FAILS=$((FAILS + 1))
        diff "$W/snap-0.1.0.txt" "$W/snap-0.2.0.txt" > "$OUT/cases/up-kept-keys-settings-mail-volumes.txt"
    fi
    count_case up-seed-kept seed "$K2" 0
    check up-old-images-kept '^kept' "n=0; for r in $(tr '\n' ' ' < "$W/images-0.1.0.txt"); do docker image inspect \$r >/dev/null 2>&1 || n=\$((n+1)); done; [ \$n = 0 ] && echo 'kept: every image of release 0.1.0 is still on the host'"
    check up-tag '^CONTINGENCY_TAG=0.2.0$' "cat $ENVF"

    echo "=== the mail between the upgrade and the rollback"
    traffic_start between1; sleep 12; traffic_stop between1
    count_case between1-received between1 "$K2" 0

    echo "=== the old release on the new state: refused"
    case_run newer-schema-refused 1 'newer than this release knows' \
        "$(dc $K1) run --rm --no-deps -T admin 2>&1 | tail -n 5; exit \$(( \$($(dc $K1) run --rm --no-deps -T admin >/dev/null 2>&1; echo \$?) ))"
    check newer-schema-unchanged '^schema_version = 2$' "img=\$($(dc $K2) config --images | grep /imap@) && $HELPV -v contingency_config:/c:ro \$img -c 'cat /c/settings.toml'"

    echo "=== rollback by decision, keeping the mail (same Postfix and Dovecot)"
    b=$(latest_backup)
    case_run rb-keep-mail 0 'ROLLED BACK to release 0.1.0 and verified' "sh $K1/install/rollback.sh --env $ENVF --from $b --keep-mail --timeout 240"
    check rb-keep-mail-schema-1 '^schema_version = 1$' "img=\$($(dc $K1) config --images | grep /imap@) && $HELPV -v contingency_config:/c:ro \$img -c 'cat /c/settings.toml'"
    count_case rb-keep-mail-up1 up1 "$K1" 0
    count_case rb-keep-mail-between1 between1 "$K1" 0
    snapshot "$K1" snap-rb1.txt
    if cmp -s "$W/snap-0.1.0.txt" "$W/snap-rb1.txt"; then
        echo "| rb-keep-mail-state | | | PASS | | the keys, settings, mail.toml and volumes are those of before the upgrade |" >> "$TABLE"; PASSES=$((PASSES + 1))
    else echo "| rb-keep-mail-state | | | FAIL | | the snapshot differs |" >> "$TABLE"; FAILS=$((FAILS + 1)); fi

    echo "=== upgrade again, mail, then a full rollback under traffic"
    case_run up2-0.2.0 0 'UPGRADED from release 0.1.0 to release 0.2.0' \
        "sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups --take-backup --backup-args --allow-unencrypted-keys --bundle $K2 --timeout 240"
    traffic_start between2; sleep 12; traffic_stop between2
    count_case between2-received between2 "$K2" 0
    b=$(latest_backup)
    traffic_start rb2; sleep 10
    case_run rb-full 0 'ROLLED BACK to release 0.1.0 and verified' "sh $K1/install/rollback.sh --env $ENVF --from $b --timeout 240"
    sleep 15; traffic_stop rb2
    n2=$(on "grep -c ' ok ' /tmp/traffic-between2/log")
    count_case rb-full-between2-lost between2 "$K1" "$n2"
    count_case rb-full-traffic-during rb2 "$K1" any
    count_case rb-full-up1-kept up1 "$K1" 0
}

phase_failures() {
    echo "=== upgrades that fail, each rolled back"
    for v in 0.2.90 0.2.91 0.2.92; do
        case "$v" in
            0.2.90) pat='FAILED: .*mta \(unhealthy\)' ;;
            0.2.91) pat='FAILED: admin of release 0.2.91 is not healthy' ;;
            0.2.92) pat='FAILED: the verification of release 0.2.92 failed' ;;
        esac
        case_run "up-fail-$v" 1 "$pat" \
            "sh /opt/contingency-$v/install/upgrade.sh --env $ENVF --backup-dir /backups --take-backup --backup-args --allow-unencrypted-keys --bundle /opt/contingency-$v --timeout 120"
        case "$v" in
            0.2.91)
                check up-fail-0.2.91-reason 'told to fail' "$(dc /opt/contingency-0.2.91) logs --no-color admin 2>&1 | tail -n 20"
                check up-fail-0.2.91-state-untouched '^schema_version = 1$' "img=\$($(dc $K1) config --images | grep /imap@) && $HELPV -v contingency_config:/c:ro \$img -c 'cat /c/settings.toml'" ;;
            0.2.92)
                check up-fail-0.2.92-reason 'FAIL .*(8099|port)' "sh /opt/contingency-0.2.92/install/verify-install.sh --env $ENVF 2>&1 | grep FAIL" ;;
        esac
        b=$(latest_backup)
        case_run "rb-after-$v" 0 'ROLLED BACK to release 0.1.0 and verified' "sh $K1/install/rollback.sh --env $ENVF --from $b --timeout 240"
    done
    count_case failures-up1-kept up1 "$K1" 0
    # A release whose Postfix differs (a copy of the 0.1.0 kit, its manifest
    # changed): the queue cannot be kept, refused without --replace-queue.
    case_run upgrade-then-rb-postfix-differs 3 'Postfix differs between release 0.2.0 and release 0.1.0' \
        "sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups --take-backup --backup-args --allow-unencrypted-keys --bundle $K2 --timeout 240 >/dev/null 2>&1; rm -rf /tmp/k1x && cp -r $K1 /tmp/k1x && sed -i 's/^upstream.postfix=.*/upstream.postfix=9.9.9/' /tmp/k1x/release-manifest.txt && sh /tmp/k1x/install/rollback.sh --env $ENVF --from \$(ls -1dt /backups/contingency-backup-* | head -n 1) --dry-run"
    b=$(latest_backup)
    case_run rb-after-postfix-case 0 'ROLLED BACK to release 0.1.0 and verified' "sh $K1/install/rollback.sh --env $ENVF --from $b --timeout 240"
}

phase_minor() {
    echo "=== a single-component release: 0.2.0 -> 0.3.0 (the webmail)"
    case_run minor-to-0.2.0 0 'UPGRADED from release 0.1.0 to release 0.2.0' \
        "sh $K2/install/upgrade.sh --env $ENVF --backup-dir /backups --take-backup --backup-args --allow-unencrypted-keys --bundle $K2 --timeout 240"
    on "for c in \$(docker ps -q); do docker inspect -f '{{index .Config.Labels \"com.docker.compose.service\"}} {{.Config.Image}}' \$c; done | sort" > "$W/minor-before.txt"
    case_run minor-0.3.0 0 'UPGRADED from release 0.2.0 to release 0.3.0' \
        "sh $K3/install/upgrade.sh --env $ENVF --backup-dir /backups --take-backup --backup-args --allow-unencrypted-keys --bundle $K3 --timeout 240"
    on "for c in \$(docker ps -q); do docker inspect -f '{{index .Config.Labels \"com.docker.compose.service\"}} {{.Config.Image}}' \$c; done | sort" > "$W/minor-after.txt"
    changed=$(diff "$W/minor-before.txt" "$W/minor-after.txt" | sed -n 's/^> \([a-z]*\) .*/\1/p' | tr '\n' ' ')
    { echo "before:"; cat "$W/minor-before.txt"; echo "after:"; cat "$W/minor-after.txt"; } > "$OUT/cases/minor-only-webmail.txt"
    if [ "$changed" = "webmail " ]; then r=PASS; PASSES=$((PASSES + 1)); else r=FAIL; FAILS=$((FAILS + 1)); fi
    echo "| minor-only-webmail | | | $r | | images changed: ${changed:-none} |" >> "$TABLE"
    echo "$r minor-only-webmail: changed: $changed"
    count_case minor-up1-kept up1 "$K3" 0
    check minor-volumes-never-removed '^kept' "p=contingency; n=\$(docker volume ls -q | grep -c \"^\${p}_\"); [ \$n = 5 ] && echo \"kept: the 5 volumes of the appliance, through every upgrade and rollback\""
}

phases=${*:-bundle offline upgrade failures minor}
# REUSE=1: continue on the kept host (KEEP=1 earlier), appending to the table.
if [ "${REUSE:-0}" = 1 ]; then
    echo "| (continued on the same host: $phases) | | | | | |" >> "$TABLE"
else
    {
        echo "| Case | Wanted exit | Exit | Result | Time | The line that matched |"
        echo "|---|---|---|---|---|---|"
    } > "$TABLE"
    host_new
fi
for p in $phases; do "phase_$p"; done
echo "=== $PASSES PASS, $FAILS FAIL"
[ "${KEEP:-0}" = 1 ] || docker rm -f "$HOST" >/dev/null
