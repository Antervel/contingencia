#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run inside containers.)
#
# check.sh (ticket E5-07): the monitoring check of the appliance. Read-only:
# it starts nothing, stops nothing and writes nothing on the appliance. It
# prints one status line (or, with --detail, one line per check and then the
# status line) and exits with the standard monitoring codes:
#
#   0 OK   1 WARNING   2 CRITICAL   3 UNKNOWN (the check could not run)
#
#   sh install/check.sh [options]          (from the appliance folder)
#
#   --env FILE            settings file (default ./.env)
#   --detail              one line per check, then the status line
#   --queue-warn MIN      oldest queued message older than MIN minutes while
#                         main accepts connections: warning (default 60)
#   --queue-crit MIN      the same, critical (default 1440: 24 hours)
#   --cert-warn DAYS      certificate expiry warning (default 21)
#   --cert-crit DAYS      certificate expiry critical (default 7)
#   --space-warn PCT      free space or inodes below PCT %: warning (default 20)
#   --space-crit PCT      critical (default 10)
#   --backup-dir DIR      the folder backup.sh writes to (optional)
#   --backup-days N       newest backup older than N days: warning (default 2;
#                         only with --backup-dir)
#   --no-clock            do not check the host clock synchronization
#
# What it checks (docs/SIZING.md and docs/RUNBOOKS.md say what to do):
#   - the five services run and are healthy, and were not restarted after a
#     crash in the last hour (warning), and are not in a crash loop (critical:
#     restarting, or restarted 3 times or more and up for less than a
#     minute). A crash is counted by the runtime's restart count, which only
#     the restart policy raises: a service stopped and started by an operator
#     (a backup, an upgrade) is not a crash;
#   - port 25 answers from the host, with a valid certificate for the public
#     host name (install/tls/check-cert.sh); the admin and webmail ports answer;
#   - the queue: the number of messages and the age of the oldest. A queue
#     that grows while main is unreachable is what the appliance is for: it is
#     reported, never an alarm. The age is an alarm only while main accepts
#     connections (mail should then be leaving);
#   - main reachable or unreachable, from the mail server's container
#     (informational);
#   - free space and inodes of each volume and of the container storage;
#   - the host clock is synchronized (timedatectl or chronyc; skipped when
#     neither exists);
#   - admin: a failed rollback (inconsistent), an apply that did not finish, a
#     domain whose signing key is missing, a drift found by admin's periodic
#     check (from its log, last 11 minutes);
#   - the age of the newest backup (only with --backup-dir).
# A missing optional setting is skipped, not failed. It never prints a
# message address, a password or a key. It needs the docker command (a user in
# the docker group, no root) and openssl; curl for the web ports (skipped
# without it).

set -u
# On Git Bash (the test laptop) only docker must get the paths unconverted;
# curl and openssl need the conversion. No effect on Linux.
docker() { MSYS_NO_PATHCONV=1 command docker "$@"; }

ENV_FILE=./.env
DETAIL=0
QUEUE_WARN=60
QUEUE_CRIT=1440
CERT_WARN=21
CERT_CRIT=7
SPACE_WARN=20
SPACE_CRIT=10
BACKUP_DIR=""
BACKUP_DAYS=2
CLOCK=1
while [ "$#" -gt 0 ]; do
    case "$1" in
        --env) ENV_FILE="${2:?}"; shift 2 ;;
        --detail) DETAIL=1; shift ;;
        --queue-warn) QUEUE_WARN="${2:?}"; shift 2 ;;
        --queue-crit) QUEUE_CRIT="${2:?}"; shift 2 ;;
        --cert-warn) CERT_WARN="${2:?}"; shift 2 ;;
        --cert-crit) CERT_CRIT="${2:?}"; shift 2 ;;
        --space-warn) SPACE_WARN="${2:?}"; shift 2 ;;
        --space-crit) SPACE_CRIT="${2:?}"; shift 2 ;;
        --backup-dir) BACKUP_DIR="${2:?}"; shift 2 ;;
        --backup-days) BACKUP_DAYS="${2:?}"; shift 2 ;;
        --no-clock) CLOCK=0; shift ;;
        -h|--help) sed -n '5,48p' "$0"; exit 0 ;;
        *) echo "UNKNOWN: check.sh: unknown argument $1"; exit 3 ;;
    esac
done
case "$QUEUE_WARN$QUEUE_CRIT$CERT_WARN$CERT_CRIT$SPACE_WARN$SPACE_CRIT$BACKUP_DAYS" in
    *[!0-9]*) echo "UNKNOWN: check.sh: the thresholds are whole numbers"; exit 3 ;;
esac
unknown() { echo "UNKNOWN: $*"; exit 3; }
[ -r "$ENV_FILE" ] || unknown "the settings file $ENV_FILE cannot be read"
# (Not "command -v docker": the wrapper function above would answer.)
(unset -f docker; command -v docker) >/dev/null 2>&1 || unknown "the docker command is not installed"

env_value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ENV_FILE" | tail -n 1 | tr -d '\r' \
        | sed 's/^"\(.*\)"$/\1/; s/^'"'"'\(.*\)'"'"'$/\1/'
}
PROJECT=${COMPOSE_PROJECT_NAME:-$(env_value COMPOSE_PROJECT_NAME)}
TAG=${CONTINGENCY_TAG:-$(env_value CONTINGENCY_TAG)}
{ [ -n "$PROJECT" ] && [ -n "$TAG" ]; } || unknown "COMPOSE_PROJECT_NAME or CONTINGENCY_TAG is not set in $ENV_FILE"
# The helper's image: the one the imap container runs (E5-09: a release pins
# its images by digest), else the tag.
HELPER_IMAGE=$(docker inspect -f '{{.Config.Image}}' "$(docker ps -aq --filter "label=com.docker.compose.project=$PROJECT" --filter label=com.docker.compose.service=imap | head -n 1)" 2>/dev/null)
[ -n "$HELPER_IMAGE" ] || HELPER_IMAGE="ghcr.io/antervel/contingencia/imap:$TAG"
SERVICES="admin dkim imap mta webmail"
NOW=$(date +%s)

# The findings: LEVEL (0 OK, 1 warning, 2 critical, 9 information) and text.
WORST=0
SUMMARY=""     # the warnings and critical findings, for the status line
INFO=""        # the informational part of the status line
note() { # LEVEL TEXT
    [ "$DETAIL" = 1 ] && case "$1" in
        0) echo "ok: $2" ;; 1) echo "WARNING: $2" ;; 2) echo "CRITICAL: $2" ;; *) echo "info: $2" ;;
    esac
    case "$1" in
        1|2) [ "$1" -gt "$WORST" ] && WORST=$1; SUMMARY="${SUMMARY:+$SUMMARY; }$2" ;;
    esac
    return 0
}
info() { INFO="${INFO:+$INFO; }$1"; }

# 1. The services: running, healthy, restarted after a crash.
# The runtime's restart count rises only when the restart policy starts a
# container again after it ended by itself (a crash); a docker stop and start
# does not raise it. The count is since the container was created (an upgrade
# recreates it); the last start tells when the last restart was. (The
# runtime's event history cannot be used: it keeps the last 256 events, about
# one minute on a host with health checks.)
# One call for every container of the project: service, id, state, status
# text ("Up 2 hours (healthy)").
containers=$(docker ps -a --filter "label=com.docker.compose.project=$PROJECT" \
    --filter "label=com.docker.compose.oneoff=False" \
    --format '{{.Label "com.docker.compose.service"}} {{.ID}} {{.State}} {{.Status}}' 2>&1) \
    || unknown "the container runtime does not answer (is the user in the docker group?)"
# The restart counts and last starts of the five, in one call.
ids=$(printf '%s\n' "$containers" | awk -v list=" $SERVICES " 'index(list, " " $1 " ") { print $2 }')
# shellcheck disable=SC2086 # the ids
restarts_all=$( [ -n "$ids" ] && docker inspect -f '{{index .Config.Labels "com.docker.compose.service"}} {{.RestartCount}} {{.State.StartedAt}}' $ids 2>/dev/null)
mta_id=""
admin_id=""
for svc in $SERVICES; do
    line=$(printf '%s\n' "$containers" | awk -v s="$svc" '$1 == s { print; exit }')
    if [ -z "$line" ]; then
        note 2 "$svc does not exist"
        continue
    fi
    # shellcheck disable=SC2086 # the fields of one line
    set -- $line
    id=$2
    status=$3
    case "$line" in
        *"(healthy)"*) health=healthy ;;
        *"(unhealthy)"*) health=unhealthy ;;
        *"(health: starting)"*) health=starting ;;
        *) health=none ;;
    esac
    rs=$(printf '%s\n' "$restarts_all" | awk -v s="$svc" '$1 == s { print $2, $3; exit }')
    restarts=${rs%% *}
    started=$(date -d "${rs#* }" +%s 2>/dev/null || echo 0)
    up=$((NOW - started))
    case "$status/$health" in
        running/healthy|running/none) note 0 "$svc running and healthy" ;;
        running/starting) note 1 "$svc is starting" ;;
        running/unhealthy) note 2 "$svc is unhealthy" ;;
        restarting/*) note 2 "$svc is restarting (crash loop)" ;;
        *) note 2 "$svc is not running ($status)" ;;
    esac
    if [ "${restarts:-0}" -ge 3 ] && [ "$up" -lt 60 ]; then
        note 2 "$svc is in a crash loop ($restarts restarts after a crash; up ${up}s)"
    elif [ "${restarts:-0}" -ge 1 ] && [ "$up" -lt 3600 ]; then
        note 1 "$svc was restarted after a crash $((up / 60)) minutes ago ($restarts restarts since it was created)"
    fi
    [ "$svc" = mta ] && [ "$status" = running ] && mta_id=$id
    [ "$svc" = admin ] && [ "$status" = running ] && admin_id=$id
done

# 2. The ports, from the host.
host_port() { # BIND default-port -> host:port to connect to
    case "$1" in
        "") echo "127.0.0.1:$2" ;;
        0.0.0.0:*) echo "127.0.0.1:${1##*:}" ;;
        *) echo "$1" ;;
    esac
}
CERT_SCRIPT="$(dirname "$0")/tls/check-cert.sh"
if ! command -v openssl >/dev/null 2>&1; then
    note 1 "openssl is not installed: port 25 and the certificate were not checked"
else
    smtp=$(host_port "$(env_value CONTINGENCY_SMTP_BIND)" 25)
    if [ -n "$(env_value CONTINGENCY_TLS_DIR)" ] && [ -f "$CERT_SCRIPT" ]; then
        # check-cert.sh connects to port 25 (STARTTLS): a certificate served
        # there proves the greeting too, with no second connection.
        out=$(sh "$CERT_SCRIPT" --env "$ENV_FILE" --days "$CERT_WARN" --crit-days "$CERT_CRIT" 2>&1)
        rc=$?
        if printf '%s\n' "$out" | grep -q 'served on port 25'; then
            note 0 "port 25 ($smtp) answers and offers STARTTLS"
        else
            note 2 "port 25 ($smtp) does not answer with a mail greeting"
            out=$(printf '%s\n' "$out" | grep -v 'did not serve a certificate')
            printf '%s\n' "$out" | grep -q '^CRITICAL' && rc=2
            printf '%s\n' "$out" | grep -q '^WARNING' || [ "$rc" = 2 ] || rc=0
        fi
        bad=$(printf '%s\n' "$out" | grep -v '^OK:' | sed 's/^[A-Z]*: //' | paste -sd '|' - | sed 's/|/; /g')
        case "$rc" in
            0) note 0 "certificate: $(printf '%s\n' "$out" | head -n 1 | sed 's/^OK: //')" ;;
            1) note 1 "certificate: $bad" ;;
            *) note 2 "certificate: $bad" ;;
        esac
    else
        if openssl s_client -starttls smtp -connect "$smtp" </dev/null >/dev/null 2>&1; then
            note 0 "port 25 ($smtp) answers and offers STARTTLS"
        else
            note 2 "port 25 ($smtp) does not answer with a mail greeting"
        fi
        note 9 "certificate: not checked (CONTINGENCY_TLS_DIR not set)"
    fi
fi
if command -v curl >/dev/null 2>&1; then
    a=$(host_port "$(env_value CONTINGENCY_ADMIN_BIND)" 8080)
    if curl -fsS --max-time 5 "http://$a/healthz" >/dev/null 2>&1; then note 0 "admin answers ($a)"
    else note 2 "admin does not answer on $a"; fi
    w=$(env_value CONTINGENCY_WEBMAIL_BIND)
    if [ -n "$w" ]; then
        w=$(host_port "$w" 80)
        if curl -fsS --max-time 5 -o /dev/null "http://$w/" 2>/dev/null; then note 0 "webmail answers ($w)"
        else note 2 "webmail does not answer on $w"; fi
    fi
else
    note 9 "the web ports: not checked (curl is not installed)"
fi

# 3. main and the queue, from the mail server's container.
if [ -n "$mta_id" ]; then
    # One call: main's reachability (the next hop of the first relayed domain,
    # a greeting within 4 seconds in all: a name that does not resolve can
    # take 10 to 16 seconds to fail, so the probe is cut off; it counts as
    # unreachable; a process the probe leaves behind would hold a pipe open,
    # so only the exit status is read), then the queue's arrival times only.
    out=$(docker exec "$mta_id" sh -c '
        hop=$(sed -n "s/^[^#][^[:space:]]*[[:space:]]*relay:\(.*\)/\1/p" "$(postconf -h transport_maps | sed "s/^[a-z]*://; s/[ ,].*//")" | head -n 1)
        if [ -z "$hop" ]; then echo main none
        elif timeout -s KILL 4 sh -c "posttls-finger -l none -L routine -o smtp_connect_timeout=3s -o smtp_helo_timeout=3s \"$hop\" 2>&1 | grep -q \"< 220\"" >/dev/null 2>&1 </dev/null; then echo main yes
        else echo main no; fi
        postqueue -j 2>/dev/null | sed -n "s/.*\"arrival_time\": *\([0-9]*\).*/arrival \1/p"' 2>/dev/null)
    main_up=$(printf '%s\n' "$out" | sed -n 's/^main //p')
    case "$main_up" in
        yes) info "main reachable" ;;
        no) info "main unreachable" ;;
        none) info "main: no relay destination configured" ;;
        *) main_up=unknown; info "main: not checked" ;;
    esac
    q=$(printf '%s\n' "$out" | awk -v now="$NOW" '$1 == "arrival" { n++; if (n == 1 || $2 < min) min = $2 }
        END { if (n) print n, int((now - min) / 60); else print 0, 0 }')
    count=${q% *}
    age=${q#* }
    if [ "$count" = 0 ]; then
        info "queue empty"
        note 0 "queue empty"
    else
        info "queue $count (oldest ${age} min)"
        if [ "$main_up" = yes ] && [ "$age" -ge "$QUEUE_CRIT" ]; then
            note 2 "queue: the oldest message is $age minutes old while main is reachable"
        elif [ "$main_up" = yes ] && [ "$age" -ge "$QUEUE_WARN" ]; then
            note 1 "queue: the oldest message is $age minutes old while main is reachable"
        else
            note 9 "queue: $count messages, the oldest $age minutes old"
        fi
    fi
else
    info "main and the queue: not checked (mta is not running)"
fi

# 4. The volumes, the container storage, and admin's files: one helper
# container with every volume mounted read-only (the image's Compose labels
# are blanked: finding E5-06-F1). It prints only sizes, step names and domain
# names.
helper_out=$(docker run --rm --network none --read-only --cap-drop ALL --cap-add DAC_READ_SEARCH \
    --label com.docker.compose.project= --label com.docker.compose.service= --label contingency.check-helper=1 \
    --security-opt no-new-privileges \
    -v "${PROJECT}_config:/v/config:ro" -v "${PROJECT}_dkim-keys:/v/dkim-keys:ro" \
    -v "${PROJECT}_mail:/v/mail:ro" -v "${PROJECT}_queue:/v/queue:ro" \
    -v "${PROJECT}_webmail-db:/v/webmail-db:ro" --entrypoint sh "$HELPER_IMAGE" -c '
    for v in config dkim-keys mail queue webmail-db /; do
        d=/v/$v; [ "$v" = / ] && d=/ && v=container-storage
        set -- $(df -Pk "$d" | tail -n 1); b=$2; a=$4
        set -- $(df -Pi "$d" | tail -n 1); echo "space $v $b $a $2 $4"
    done
    # Enabled domains whose signing key file is missing.
    awk "/^\[\[domains\]\]/ { d = \"\" } /^domain = / { gsub(/\"/, \"\", \$3); d = \$3 }
         /^enabled = true/ && d != \"\" { print d }" /v/config/mail.toml 2>/dev/null |
    while read -r d; do [ -f "/v/dkim-keys/$d/$d.key" ] || echo "keymissing $d"; done
    # The last apply or reconcile in the journal: its last event and time.
    tail -n 400 /v/config/journal 2>/dev/null | awk "
        \$3 == \"begin\" || \$3 == \"reconcile-begin\" { id = \$1; ev = \$3; t = \$2; res = \"\" }
        \$1 == id { ev = \$3; t = \$2; if (\$3 == \"end\") res = \$0 }
        END { if (id != \"\") { print \"journal\", ev, t; if (res ~ /rollback failed/) print \"journal rollback-failed\" } }"
' 2>/dev/null) || helper_out=""
if [ -z "$helper_out" ]; then
    note 1 "the volumes could not be read (do they exist? is the helper image $HELPER_IMAGE present?)"
fi
# One line per file system: the lowest free percentage (space or inodes),
# the name, the free space %, the free MB, the free inodes % (some file
# systems report no inodes: no inode limit).
spaces=$(printf '%s\n' "$helper_out" | awk '$1 == "space" {
    pct = int($4 * 100 / ($3 > 0 ? $3 : 1)); ipct = ($5 > 0) ? int($6 * 100 / $5) : 100
    print (ipct < pct ? ipct : pct), $2, pct, int($4 / 1024), ipct }')
while read -r low name pct mb ipct; do
    [ -n "$low" ] || continue
    text="$name: $pct% free ($mb MB), inodes $ipct% free"
    if [ "$low" -lt "$SPACE_CRIT" ]; then note 2 "$text"
    elif [ "$low" -lt "$SPACE_WARN" ]; then note 1 "$text"
    else note 0 "$text"; fi
done <<EOF
$spaces
EOF
missing=$(printf '%s\n' "$helper_out" | sed -n 's/^keymissing //p' | paste -sd ' ' -)
[ -n "$missing" ] && note 1 "the signing key is missing for: $missing (its mail is not signed)"
jline=$(printf '%s\n' "$helper_out" | grep '^journal ' | grep -v rollback-failed)
if printf '%s\n' "$helper_out" | grep -q '^journal rollback-failed'; then
    note 2 "admin: the last apply failed and its rollback failed (inconsistent); see the Status page"
elif [ -n "$jline" ]; then
    # shellcheck disable=SC2086 # the fields of one line
    set -- $jline
    case "$2" in
        end|reconciled) note 0 "admin: the last change finished" ;;
        *)
            t=$(date -d "$3" +%s 2>/dev/null || echo "$NOW")
            if [ $((NOW - t)) -gt 600 ]; then
                note 1 "admin: an apply did not finish (last step at $3); see the Status page"
            else
                note 0 "admin: a change is being applied"
            fi ;;
    esac
fi
if [ -n "$admin_id" ]; then
    drift=$(docker logs --since 11m "$admin_id" 2>&1 | grep -c ' drift' || true)
    [ "${drift:-0}" -gt 0 ] && note 1 "admin: drift found by its periodic check; see the Status page"
fi

# 5. The host clock.
if [ "$CLOCK" = 1 ]; then
    if command -v timedatectl >/dev/null 2>&1 && sync=$(timedatectl show -p NTPSynchronized --value 2>/dev/null); then
        if [ "$sync" = yes ]; then note 0 "host clock synchronized"
        else note 1 "the host clock is not synchronized (DKIM signature times, certificates and queue ages depend on it)"; fi
    elif command -v chronyc >/dev/null 2>&1; then
        if chronyc -n tracking 2>/dev/null | grep -q 'Leap status *: Normal'; then note 0 "host clock synchronized (chrony)"
        else note 1 "the host clock is not synchronized (chrony)"; fi
    else
        note 9 "host clock: not checked (no timedatectl or chronyc)"
    fi
fi

# 6. The newest backup.
if [ -n "$BACKUP_DIR" ]; then
    newest=$(find "$BACKUP_DIR" -mindepth 1 -maxdepth 1 -name 'contingency-backup-*' 2>/dev/null | LC_ALL=C sort | tail -n 1)
    if [ -z "$newest" ]; then
        note 1 "backup: none in $BACKUP_DIR"
    else
        stamp=$(sed -n 's/^created=//p' "$newest/MANIFEST" 2>/dev/null)
        t=$(printf '%s\n' "$stamp" | sed 's/^\(....\)\(..\)\(..\)T\(..\)\(..\)\(..\)Z$/\1-\2-\3 \4:\5:\6Z/')
        t=$(date -d "$t" +%s 2>/dev/null || echo 0)
        days=$(( (NOW - t) / 86400 ))
        if [ "$t" = 0 ]; then note 1 "backup: the newest ($newest) has no readable MANIFEST"
        elif [ "$days" -ge "$BACKUP_DAYS" ]; then note 1 "backup: the newest is $days days old"
        else note 0 "backup: the newest is from $stamp"; fi
    fi
fi

case "$WORST" in 0) state=OK ;; 1) state=WARNING ;; *) state=CRITICAL ;; esac
echo "$state: ${SUMMARY:+$SUMMARY; }${INFO:-no information}"
exit "$WORST"
