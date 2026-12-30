#!/bin/sh
# check-space.sh (ticket E5-06): the free-space and inode guard of the
# appliance's volumes. Read-only: it changes nothing.
#
#   sh install/check-space.sh [--env FILE] [--warn PCT] [--crit PCT]
#
#   --env FILE   the settings file (default ./.env)
#   --warn PCT   warn when less than PCT % of the space or of the inodes of a
#                volume is free (default 20)
#   --crit PCT   critical below PCT % (default 10)
#
# Prints one line per volume: OK, WARN or CRIT, the free space and the free
# inodes. Exit status: 0 all OK; 1 a warning; 2 a critical condition; 3 the
# check could not run. The check script of E5-07 runs it; a monitoring system
# can run it too.
#
# Why it matters (docs/FINDINGS-E5.md, E5-06): when the queue's file system has
# less free space than 1.5 times the message size limit, the mail server
# refuses new mail with a temporary error (senders retry); when the mail
# volume is full, the copies wait in the queue. The volumes normally share the
# host's disk, so one full volume usually means all are full. Mailbox quotas
# are out of scope: one mailbox can fill the mail volume, and this guard is the
# only protection.

set -u
export MSYS_NO_PATHCONV=1

ENV_FILE=./.env
WARN=20
CRIT=10
while [ "$#" -gt 0 ]; do
    case "$1" in
        --env) ENV_FILE="${2:?}"; shift 2 ;;
        --warn) WARN="${2:?}"; shift 2 ;;
        --crit) CRIT="${2:?}"; shift 2 ;;
        -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
        *) echo "check-space: unknown argument $1" >&2; exit 3 ;;
    esac
done
case "$WARN$CRIT" in *[!0-9]*|'') echo "check-space: --warn and --crit take whole percents" >&2; exit 3 ;; esac
[ -f "$ENV_FILE" ] || { echo "check-space: the settings file $ENV_FILE does not exist" >&2; exit 3; }

env_value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ENV_FILE" | tail -n 1 \
        | sed 's/^"\(.*\)"$/\1/; s/^'"'"'\(.*\)'"'"'$/\1/'
}
PROJECT=${COMPOSE_PROJECT_NAME:-$(env_value COMPOSE_PROJECT_NAME)}
TAG=${CONTINGENCY_TAG:-$(env_value CONTINGENCY_TAG)}
if [ -z "$PROJECT" ] || [ -z "$TAG" ]; then
    echo "check-space: COMPOSE_PROJECT_NAME or CONTINGENCY_TAG is not set" >&2; exit 3
fi
# The helper's image: the one the imap container runs (E5-09: a release pins
# its images by digest), else the tag.
HELPER_IMAGE=$(docker inspect -f '{{.Config.Image}}' "$(docker ps -aq --filter "label=com.docker.compose.project=$PROJECT" --filter label=com.docker.compose.service=imap | head -n 1)" 2>/dev/null)
[ -n "$HELPER_IMAGE" ] || HELPER_IMAGE="ghcr.io/antervel/contingencia/imap:$TAG"

WORST=0
for v in config dkim-keys mail queue webmail-db; do
    vol="${PROJECT}_$v"
    # One line: total and available 1K blocks, total and free inodes. (The
    # image's Compose labels are blanked: finding E5-06-F1.)
    line=$(docker run --rm --network none --read-only --cap-drop ALL \
        --label com.docker.compose.project= --label com.docker.compose.service= \
        --security-opt no-new-privileges -v "$vol:/v:ro" --entrypoint sh "$HELPER_IMAGE" \
        -c 'set -- $(df -Pk /v | tail -n 1); b=$2; a=$4; set -- $(df -Pi /v | tail -n 1); echo "$b $a $2 $4"' 2>/dev/null) \
        || { echo "CRIT $v: cannot be read (does $vol exist?)"; WORST=2; continue; }
    # shellcheck disable=SC2086 # four numbers
    set -- $line
    blocks=$1; avail=$2; inodes=$3; ifree=$4
    pct=$((avail * 100 / (blocks > 0 ? blocks : 1)))
    # Some file systems report no inode count (0): no inode limit.
    if [ "$inodes" -gt 0 ] 2>/dev/null; then ipct=$((ifree * 100 / inodes)); else ipct=100; fi
    low=$pct; [ "$ipct" -lt "$low" ] && low=$ipct
    level=OK; code=0
    if [ "$low" -lt "$CRIT" ]; then level=CRIT; code=2
    elif [ "$low" -lt "$WARN" ]; then level=WARN; code=1; fi
    [ "$code" -gt "$WORST" ] && WORST=$code
    printf '%s %s: %s%% free (%s MB), inodes %s%% free\n' "$level" "$v" "$pct" "$((avail / 1024))" "$ipct"
done
exit "$WORST"
