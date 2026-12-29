#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run on the test host.)
#
# kit.sh (ticket E5-08, test only): the test harness of the installer kit
# (install/preflight.sh, install.sh, verify-install.sh). Each test host is a
# new Docker-in-Docker container (its own engine, no volume, no image of the
# appliance), with the release files copied in and a settings file and a
# certificate (host-setup.sh). The appliance's images come in an offline-style
# bundle (docker save + SHA256SUMS) built from the laptop's release images;
# the webmail image is pulled from its registry, as on a real host.
#
#   sh prototype/tests/e5-08/kit.sh [phase...]
#     bundle      build the bundle and images.lock (again)
#     a           host A: the preflight cases, the refused installs, the
#                 dry run, a clean install, the re-run, the verify cases and
#                 the smoke test
#     b           host B: an install interrupted twice (kill -9), continued
#   (default: bundle a b). KEEP=1 keeps the hosts afterwards.
#
# Results: prototype/tests/output/e5-08/cases.md (the table: case, wanted
# exit code, exit code, result, the line that matched) and one output file
# per case in prototype/tests/output/e5-08/cases/.

set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
TAG=${CONTINGENCY_TAG:-0.0.0-local}
OUT=prototype/tests/output/e5-08
W=$OUT/work
mkdir -p "$OUT/cases" "$W"
REPO=$(pwd -W 2>/dev/null || pwd)
IMG=contingency-e506-host:28.3.3-bundled
HOST=""
TABLE=$OUT/cases.md
log() { echo "$*"; }
# shellcheck source=install/lib/common.sh
. install/lib/common.sh

on() { docker exec -i "$HOST" sh -c "$*"; }
ENVF=/etc/contingency/.env
IN="cd /opt/contingency &&"
PRE="$IN sh install/preflight.sh --bundle /bundle"
# The same, with an environment for the script: "$IN" then VAR=value $PREX.
PREX="sh install/preflight.sh --bundle /bundle"
INS="$IN sh install/install.sh --bundle /bundle"
VER="$IN sh install/verify-install.sh"
ADM="$IN export COMPOSE='docker compose --env-file $ENVF -f compose.release.yaml' TESTS_TMP=/tmp ADMIN_URL=http://127.0.0.1:8080 ADMIN_PASSWORD=kit-admin-pass-1 && . /src/prototype/tests/lib/admin.sh &&"
DC="$IN docker compose --env-file $ENVF -f compose.release.yaml"
HELP="docker run --rm --network none --user 0:0 --label com.docker.compose.project= --label com.docker.compose.service= --entrypoint sh"
PASSES=0
FAILS=0

# case_run NAME WANT_RC PATTERN COMMAND: runs COMMAND on the host; PASS when
# the exit code is WANT_RC and a line matches PATTERN (extended regex).
case_run() {
    name=$1; want=$2; pat=$3; shift 3
    t0=$(date +%s)
    out=$(on "$*" 2>&1); rc=$?
    printf '%s\n' "$out" > "$OUT/cases/$name.txt"
    line=$(printf '%s\n' "$out" | grep -E -m 1 -- "$pat" | tr -s ' ' | cut -c1-160 | sed 's/|/\\|/g')
    if [ "$rc" = "$want" ] && [ -n "$line" ]; then r=PASS; PASSES=$((PASSES + 1)); else r=FAIL; FAILS=$((FAILS + 1)); fi
    echo "| $name | $want | $rc | $r | $(( $(date +%s) - t0 ))s | ${line:-(no line matched: $pat)} |" >> "$TABLE"
    log "$r $name: exit $rc (wanted $want): ${line:-no match for $pat}"
}

# file_case NAME PATTERN FILE [absent]: a check of an earlier case's output
# (on the laptop): PASS when a line matches PATTERN, or, with "absent", when
# none does.
file_case() {
    name=$1; pat=$2; file=$3
    line=$(grep -E -m 1 -- "$pat" "$file" 2>/dev/null | tr -s ' ' | cut -c1-160 | sed 's/|/\\|/g')
    if [ "${4:-}" = absent ]; then
        if [ -z "$line" ]; then r=PASS; line="no line matches: $pat"; else r=FAIL; fi
    elif [ -n "$line" ]; then r=PASS; else r=FAIL; line="(no line matched: $pat)"; fi
    [ "$r" = PASS ] && PASSES=$((PASSES + 1)) || FAILS=$((FAILS + 1))
    echo "| $name | | | $r | | $line |" >> "$TABLE"
    log "$r $name: $line"
}

phase_bundle() {
    log "=== bundle: the four release images, SHA256SUMS, images.lock"
    mkdir -p "$W/bundle"
    : > "$W/images.lock"
    for i in admin dkim imap mta; do
        ref=ghcr.io/antervel/contingencia/$i:$TAG
        docker save "$ref" -o "$W/bundle/$i.tar" || exit 1
        echo "ghcr.io/antervel/contingencia/$i:\${CONTINGENCY_TAG} $(image_fingerprint "$ref")" >> "$W/images.lock"
    done
    wm=$(sed -n 's/^ *image: \(roundcube\/roundcubemail@sha256:[0-9a-f]*\).*/\1/p' compose.release.yaml)
    echo "$wm $(image_fingerprint "$wm")" >> "$W/images.lock"
    (cd "$W/bundle" && sha256sum ./*.tar > SHA256SUMS)
    ls -la "$W/bundle"; cat "$W/images.lock"
}

host_new() { # NAME
    HOST=$1
    docker rm -f "$HOST" >/dev/null 2>&1
    docker run -d --privileged --name "$HOST" --hostname kit-host -e DOCKER_TLS_CERTDIR= \
        -v "$REPO:/src:ro" -v "$REPO/$W/bundle:/bundle:ro" "$IMG" >/dev/null || exit 1
    on 'i=0; until docker info >/dev/null 2>&1 || [ $i -gt 60 ]; do sleep 1; i=$((i+1)); done'
    on "KIT_TAG=$TAG sh /src/prototype/tests/e5-08/host-setup.sh"
    docker cp "$W/images.lock" "$HOST:/opt/contingency/images.lock"
}
env_variant() { # NAME SED-EXPRESSION: /etc/contingency/NAME.env
    on "sed '$2' $ENVF > /etc/contingency/$1.env && chmod 600 /etc/contingency/$1.env"
}
stand_in() { # DIR ANSWER: a stand-in timedatectl that answers ANSWER
    on "mkdir -p $1 && printf '#!/bin/sh\necho $2\n' > $1/timedatectl && chmod +x $1/timedatectl"
}

phase_a() {
    host_new contingency-e508-a
    log "=== host A: preflight"
    case_run pf-clean 0 '^READY' "$PRE --env $ENVF"
    case_run pf-clock-unknown 0 '^UNKNOWN +clock' "$PRE --env $ENVF"
    stand_in /tmp/clock-no no
    case_run pf-clock-off 1 '^FAIL +clock: not synchronized' "$IN PATH=/tmp/clock-no:\$PATH $PREX --env $ENVF"
    stand_in /tmp/clock-yes yes
    case_run pf-clock-ok 0 '^PASS +clock: synchronized' "$IN PATH=/tmp/clock-yes:\$PATH $PREX --env $ENVF"
    case_run pf-os-supported 0 '^PASS +operating system: ubuntu 24.04' "printf 'ID=ubuntu\nVERSION_ID=\"24.04\"\n' > /tmp/os && $IN PREFLIGHT_OS_RELEASE=/tmp/os $PREX --env $ENVF"
    case_run pf-os-other 0 '^WARN +operating system: alpine' "$PRE --env $ENVF"
    case_run pf-no-docker 1 '^FAIL +container runtime: the docker command is not installed' "$IN PATH=/usr/sbin:/usr/bin:/sbin:/bin $PREX --env $ENVF"
    on 'nohup nc -l -p 25 >/dev/null 2>&1 & echo started'
    case_run pf-port-in-use 1 'FAIL +settings: CONTINGENCY_SMTP_BIND: port 25 is already in use' "$PRE --env $ENVF"
    case_run install-port-in-use 1 'readiness check found a FAIL' "$INS --env $ENVF"
    case_run install-port-in-use-nothing 0 '^volumes: 0$' 'echo "volumes: $(docker volume ls -q | wc -l)"'
    on 'pkill -x nc; true'
    env_variant gid 's/^DOCKER_GID=.*/DOCKER_GID=12345/'
    case_run pf-wrong-gid 1 '^FAIL +socket: .*DOCKER_GID=12345' "$PRE --env /etc/contingency/gid.env"
    case_run install-wrong-gid 1 'readiness check found a FAIL' "$INS --env /etc/contingency/gid.env"
    env_variant expired 's#^CONTINGENCY_TLS_CERT=.*#CONTINGENCY_TLS_CERT=/etc/contingency/cert-variants/expired-fullchain.pem#; s#^CONTINGENCY_TLS_KEY=.*#CONTINGENCY_TLS_KEY=/etc/contingency/cert-variants/expired.key#'
    case_run pf-expired-cert 1 'FAIL +settings: CONTINGENCY_TLS_CERT: .* has expired' "$PRE --env /etc/contingency/expired.env"
    case_run install-expired-cert 1 'readiness check found a FAIL' "$INS --env /etc/contingency/expired.env"
    env_variant nochain 's#^CONTINGENCY_TLS_CERT=.*#CONTINGENCY_TLS_CERT=/etc/contingency/cert-variants/good.pem#'
    case_run pf-no-chain 1 '^FAIL +certificate: the file holds the certificate only' "$PRE --env /etc/contingency/nochain.env"
    env_variant othername 's#^CONTINGENCY_TLS_CERT=.*#CONTINGENCY_TLS_CERT=/etc/contingency/cert-variants/other-fullchain.pem#; s#^CONTINGENCY_TLS_KEY=.*#CONTINGENCY_TLS_KEY=/etc/contingency/cert-variants/other.key#'
    case_run pf-wrong-name 1 'FAIL +settings: CONTINGENCY_TLS_CERT: .* does not name backup.client.test' "$PRE --env /etc/contingency/othername.env"
    env_variant wrongkey 's#^CONTINGENCY_TLS_KEY=.*#CONTINGENCY_TLS_KEY=/etc/contingency/cert-variants/other.key#'
    case_run pf-wrong-key 1 'FAIL +settings: CONTINGENCY_TLS_KEY: .* does not belong' "$PRE --env /etc/contingency/wrongkey.env"
    env_variant bind 's/^CONTINGENCY_SMTP_BIND=.*/CONTINGENCY_SMTP_BIND=192.0.2.99:25/'
    case_run pf-bind-not-here 1 '^FAIL +CONTINGENCY_SMTP_BIND: 192.0.2.99 is not an address of this host' "$PRE --env /etc/contingency/bind.env"
    env_variant latest 's/^CONTINGENCY_TAG=.*/CONTINGENCY_TAG=latest/'
    case_run pf-unpinned-tag 1 'FAIL +settings: CONTINGENCY_TAG: "latest" is not pinned' "$PRE --env /etc/contingency/latest.env"
    env_variant secret '$a ADMIN_PASSWORD=not-a-real-password'
    case_run pf-secret-in-file 1 'FAIL +settings: ADMIN_PASSWORD: a secret must not be in this file' "$PRE --env /etc/contingency/secret.env"
    case_run pf-main-unreachable 0 '^WARN +main: 192.0.2.1:25 does not answer' "$PRE --env $ENVF --main 192.0.2.1"
    case_run pf-outbound-blocked 0 '^WARN +outgoing port 25: 192.0.2.1 does not answer' "$PRE --env $ENVF --outbound-host 192.0.2.1"
    case_run pf-dns 0 '^WARN +DNS: backup.client.test does not resolve' "$PRE --env $ENVF"
    case_run pf-bundle-bad 1 '^FAIL +bundle: a file in .* does not match its checksum' "rm -rf /tmp/bad && cp -r /bundle /tmp/bad && echo x >> /tmp/bad/dkim.tar && $IN sh install/preflight.sh --env $ENVF --bundle /tmp/bad"
    case_run pf-registry-missing 1 '^(FAIL|UNKNOWN) +image: ' "sed 's/^CONTINGENCY_TAG=.*/CONTINGENCY_TAG=9.9.9-nonexistent/' $ENVF > /tmp/tag.env && chmod 600 /tmp/tag.env && $IN sh install/preflight.sh --env /tmp/tag.env"
    case_run pf-registry-offline 0 '^WARN +image: .* not present, and the registry was not checked' "$IN sh install/preflight.sh --env $ENVF --no-outside"

    log "=== host A: dry run, clean install, re-run"
    case_run install-dry-run 0 'would run: docker volume create' "$INS --env $ENVF --dry-run"
    case_run install-dry-run-nothing 0 '^volumes: 0 containers: 0$' 'echo "volumes: $(docker volume ls -q | wc -l) containers: $(docker ps -aq | wc -l)"'
    case_run install-clean 0 'INITIAL ADMINISTRATOR PASSWORD' "$INS --env $ENVF"
    case_run install-password-file-gone 0 '^gone$' 'test ! -e /etc/contingency/secrets/admin-password && test ! -e /etc/contingency/secrets/.admin-password.generated && echo gone'
    pw=$(sed -n '/INITIAL ADMINISTRATOR PASSWORD/{n;s/^ *//p}' "$OUT/cases/install-clean.txt" | tr -d '\r')
    case_run install-password-works 0 '^303$' "$ADM ADMIN_PASSWORD='$pw' && admin_login"
    snap='docker ps -a --format "{{.Names}} {{.ID}} {{.CreatedAt}} {{.Status}}" | sed "s/ Up .*//" | sort; docker volume ls -q | sort; ls -l /etc/contingency/tls; ls -la /etc/contingency/secrets'
    on "$snap" > "$W/a-before.txt" 2>&1
    case_run install-rerun 0 'the administrator already exists' "$INS --env $ENVF"
    on "$snap" > "$W/a-after.txt" 2>&1
    case_run install-rerun-unchanged 0 '^unchanged$' "$(printf 'test "%s" = "%s" && echo unchanged || echo changed' "$(md5sum < "$W/a-before.txt")" "$(md5sum < "$W/a-after.txt")")"
    file_case install-rerun-no-password 'INITIAL ADMINISTRATOR PASSWORD' "$OUT/cases/install-rerun.txt" absent
    case_run pf-installed 0 'INFO +an installation of "contingency" exists' "$PRE --env $ENVF"
    env_variant otherproject 's/^COMPOSE_PROJECT_NAME=.*/COMPOSE_PROJECT_NAME=second/'
    case_run pf-other-project 1 'FAIL +an appliance with the project name "contingency" exists' "$PRE --env /etc/contingency/otherproject.env"

    log "=== host A: verify"
    case_run verify-clean 0 'THE INSTALLATION WORKS' "$VER --env $ENVF"
    on "$ADM admin_reset_password && admin_login >/dev/null && admin_form /domains/new name=client.test >/dev/null && admin_confirm && admin_form /mailboxes/add domain=client.test local_part=alice password=kit-alice-pass-1 password2=kit-alice-pass-1 >/dev/null && admin_confirm" > "$W/a-domain.txt" 2>&1
    on 'umask 077; echo kit-alice-pass-1 > /etc/contingency/alice.pw'
    case_run verify-domain 0 'PASS +signing key: client.test, matches' "$VER --env $ENVF --report /tmp/report.txt"
    case_run verify-report 0 '^  release: ' 'cat /tmp/report.txt'
    case_run verify-smoke 0 'PASS +smoke: the message is in the mailbox' "$VER --env $ENVF --smoke-mailbox alice@client.test --smoke-password-file /etc/contingency/alice.pw --smoke-send-to someone@example.org"
    on "$DC stop dkim" >/dev/null 2>&1
    case_run verify-stopped 1 'FAIL +dkim: exited' "$VER --env $ENVF"
    on "$DC up -d --wait dkim" >/dev/null 2>&1
    on "$HELP -v contingency_dkim-keys:/k ghcr.io/antervel/contingencia/imap:$TAG -c 'mv /k/client.test/client.test.key /k/client.test/kit-moved'"
    case_run verify-missing-key 1 'FAIL +signing key: client.test has no key' "$VER --env $ENVF"
    on "$HELP -v contingency_dkim-keys:/k ghcr.io/antervel/contingencia/imap:$TAG -c 'mv /k/client.test/kit-moved /k/client.test/client.test.key'"
    on "cat /etc/contingency/cert-variants/other.key /etc/contingency/cert-variants/other-fullchain.pem > /etc/contingency/tls/mail.pem.kit && cp /etc/contingency/tls/mail.pem /tmp/mail.pem.good && mv /etc/contingency/tls/mail.pem.kit /etc/contingency/tls/mail.pem && chmod 600 /etc/contingency/tls/mail.pem && $DC exec -T mta postfix reload" >/dev/null 2>&1
    case_run verify-wrong-cert 1 'FAIL +certificate: ' "sleep 3; $VER --env $ENVF"
    on "cp /tmp/mail.pem.good /etc/contingency/tls/mail.pem && chmod 600 /etc/contingency/tls/mail.pem && $DC exec -T mta postfix reload" >/dev/null 2>&1
    on "printf 'services:\n  imap:\n    ports: [\"127.0.0.1:1143:143\"]\n' > /tmp/extra-port.yaml && $DC -f /tmp/extra-port.yaml up -d --wait imap" >/dev/null 2>&1
    case_run verify-extra-port 1 'FAIL +audit: imap.*publish' "$VER --env $ENVF"
    on "$DC up -d --wait imap" >/dev/null 2>&1
    on "$HELP -v contingency_config:/c ghcr.io/antervel/contingencia/imap:$TAG -c 'cp -p /c/mail.toml /c/kit-mail.toml.good && echo \"this is [not toml\" >> /c/mail.toml'"
    case_run verify-unhealthy 1 'FAIL +admin: running unhealthy' "i=0; until [ \"\$(docker inspect -f '{{.State.Health.Status}}' contingency-admin-1)\" = unhealthy ] || [ \$i -gt 90 ]; do sleep 2; i=\$((i+1)); done; $VER --env $ENVF"
    on "$HELP -v contingency_config:/c ghcr.io/antervel/contingencia/imap:$TAG -c 'mv /c/kit-mail.toml.good /c/mail.toml'"
    on "i=0; until [ \"\$(docker inspect -f '{{.State.Health.Status}}' contingency-admin-1)\" = healthy ] || [ \$i -gt 90 ]; do sleep 2; i=\$((i+1)); done"
    case_run verify-restored 0 'THE INSTALLATION WORKS' "$VER --env $ENVF"
    [ "${KEEP:-0}" = 1 ] || docker rm -f contingency-e508-a >/dev/null 2>&1
}

phase_b() {
    host_new contingency-e508-b
    log "=== host B: an install interrupted (kill -9) twice, then continued; main unreachable"
    # A script on the host (a command line naming the processes would match
    # its own pkill): start install.sh, kill it and its children with SIGKILL
    # when its output shows PATTERN.
    on "cat > /tmp/kill-at.sh" <<'EOF'
cd /opt/contingency || exit 1
(sh install/install.sh --env /etc/contingency/.env --bundle /bundle --main 192.0.2.1 > /tmp/run.txt 2>&1 &)
i=0
until grep -q "$1" /tmp/run.txt || [ $i -gt 600 ]; do sleep 1; i=$((i+1)); done
sleep 2
pkill -9 -f install/install.sh
pkill -9 -f 'docker load'
pkill -9 -f 'docker compose'
pkill -9 -f 'docker run'
sleep 1
cat /tmp/run.txt
echo "--- killed with SIGKILL after: $1"
EOF
    kill_at() { on "sh /tmp/kill-at.sh '$1'"; }
    kill_at 'Step 5 of 7' > "$OUT/cases/install-killed-1.txt" 2>&1
    case_run install-killed-1-state 0 'secret' 'echo "volumes: $(docker volume ls -q | wc -l); password file: $(ls /etc/contingency/secrets/ 2>/dev/null | tr "\n" " ")"; ls -a /etc/contingency/secrets | grep -q admin-password && echo "secret kept for the next run"'
    kill_at 'waiting for every service' > "$OUT/cases/install-killed-2.txt" 2>&1
    case_run install-continued 0 'created from a password generated by an earlier, interrupted run' "$INS --env $ENVF --main 192.0.2.1"
    file_case install-killed-1-at-images '=== Step 5 of 7: images' "$OUT/cases/install-killed-1.txt"
    file_case install-killed-2-at-start 'waiting for every service' "$OUT/cases/install-killed-2.txt"
    file_case install-killed-2-no-password 'INITIAL ADMINISTRATOR PASSWORD' "$OUT/cases/install-killed-2.txt" absent
    pw=$(sed -n '/INITIAL ADMINISTRATOR PASSWORD/{n;s/^ *//p}' "$OUT/cases/install-continued.txt" | tr -d '\r')
    case_run install-continued-password-works 0 '^303$' "$ADM ADMIN_PASSWORD='$pw' && admin_login"
    file_case install-main-unreachable 'WARN +main: 192.0.2.1:25 does not answer' "$OUT/cases/install-continued.txt"
    case_run verify-after-interruptions 0 'THE INSTALLATION WORKS' "$VER --env $ENVF"
    [ "${KEEP:-0}" = 1 ] || docker rm -f contingency-e508-b >/dev/null 2>&1
}

phases=${*:-bundle a b}
{
    echo "# E5-08 installer kit cases ($(date -u +%Y-%m-%dT%H:%M:%SZ), test host $IMG)"
    echo
    echo "| Case | Wanted | Exit | Result | Time | Line |"
    echo "|---|---|---|---|---|---|"
} > "$TABLE"
for p in $phases; do
    case "$p" in
        bundle) phase_bundle ;;
        a) phase_a ;;
        b) phase_b ;;
        *) echo "unknown phase $p" >&2; exit 2 ;;
    esac
done
echo >> "$TABLE"
echo "$PASSES PASS, $FAILS FAIL" >> "$TABLE"
log "=== $PASSES PASS, $FAILS FAIL"
