# common.sh (Epic 5, ticket E5-08): small helpers shared by preflight.sh,
# install.sh and verify-install.sh. Sourced, never run; it changes nothing.
#
#   . install/lib/common.sh
#   kit_init ENV_FILE        sets KIT_DIR (the installation folder, where
#                            compose.release.yaml is), PROJECT, TAG, COMPOSE
#   env_value NAME           a setting from the file (parsed, never sourced)
#   version_ge A B           whether version A >= B (dotted numbers)
#   say LEVEL TEXT [FIX]     one result line; counts PASS/WARN/FAIL
#
# Levels: PASS, WARN, FAIL, INFO, and UNKNOWN (a check that could not run:
# counted as a warning, never as a pass).

# shellcheck disable=SC2034 # the variables set here are used by the scripts
# On Git Bash (the test laptop) docker must get paths unconverted. No effect
# on Linux.
docker() { MSYS_NO_PATHCONV=1 command docker "$@"; }

# Whether a program is installed (a function of the same name, such as the
# docker wrapper above, does not count: found in E5-08).
have_program() { (unset -f "$1" 2>/dev/null; command -v "$1") >/dev/null 2>&1; }

KIT_PASS=0
KIT_WARN=0
KIT_FAIL=0

say() { # LEVEL TEXT [FIX]
    case "$1" in
        PASS) KIT_PASS=$((KIT_PASS + 1)) ;;
        WARN|UNKNOWN) KIT_WARN=$((KIT_WARN + 1)) ;;
        FAIL) KIT_FAIL=$((KIT_FAIL + 1)) ;;
    esac
    printf '%-7s %s\n' "$1" "$2"
    if [ -n "${3:-}" ]; then printf '        -> %s\n' "$3"; fi
}

env_value() { # NAME (from KIT_ENV)
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$KIT_ENV" 2>/dev/null | tail -n 1 | tr -d '\r' \
        | sed 's/^"\(.*\)"$/\1/; s/^'"'"'\(.*\)'"'"'$/\1/'
}

version_ge() { # A B: A >= B, comparing up to three dotted numbers
    a=$(printf '%s' "$1" | sed 's/^v//; s/[^0-9.].*//')
    b=$(printf '%s' "$2" | sed 's/^v//; s/[^0-9.].*//')
    [ -n "$a" ] || return 1
    awk -v a="$a" -v b="$b" 'BEGIN { split(a, x, "."); split(b, y, ".")
        for (i = 1; i <= 3; i++) { if (x[i] + 0 > y[i] + 0) exit 0; if (x[i] + 0 < y[i] + 0) exit 1 }
        exit 0 }'
}

kit_init() { # ENV_FILE
    KIT_ENV=$1
    KIT_DIR=$(cd "$(dirname "$0")/.." && pwd)
    PROJECT=$(env_value COMPOSE_PROJECT_NAME)
    TAG=$(env_value CONTINGENCY_TAG)
    COMPOSE="docker compose --project-directory $KIT_DIR --env-file $KIT_ENV -f $KIT_DIR/compose.release.yaml"
    SERVICES="admin dkim imap mta webmail"
    IMAGES="admin dkim imap mta"
}

# The images of the release, as the definition names them after its
# variables are filled in (a release pins them by digest, under
# CONTINGENCY_IMAGE_MIRROR when it is set: E5-09).
kit_images() {
    $COMPOSE config --images 2>/dev/null | LC_ALL=C sort -u
}

# The image of the volume helper (the appliance's imap image): the one the
# imap container runs, else the definition's.
kit_helper_image() {
    h=$(docker inspect -f '{{.Config.Image}}' "$(docker ps -aq --filter "label=com.docker.compose.project=$PROJECT" --filter label=com.docker.compose.service=imap | head -n 1)" 2>/dev/null)
    [ -n "$h" ] || h=$(kit_images | grep '/imap[:@]' | head -n 1)
    [ -n "$h" ] || h="ghcr.io/antervel/contingencia/imap:$TAG"
    echo "$h"
}

# The release of the kit (its release-manifest.txt), empty for a development
# kit.
kit_release() {
    sed -n 's/^release=//p' "$KIT_DIR/release-manifest.txt" 2>/dev/null | head -n 1
}

# The content fingerprint of a local image: a hash of its layer contents (the
# uncompressed layer digests) and of how it starts (entrypoint, command, user,
# environment). Unlike the image ID, it is the same in every image store
# (Docker Desktop's containerd store reports another ID than a Linux engine's
# overlay2 for the same image; measured in E5-08). E5-09 may replace it with
# the registry's signed digests.
image_fingerprint() { # REF
    docker image inspect -f '{{json .RootFS.Layers}} {{json .Config.Entrypoint}} {{json .Config.Cmd}} {{json .Config.User}} {{json .Config.Env}}' "$1" 2>/dev/null \
        | sha256sum | cut -d' ' -f1
}

# Wait until every service is healthy (or TIMEOUT seconds pass). Prints the
# first service that is not, and returns 1, on a timeout.
kit_wait_healthy() { # TIMEOUT SERVICE...
    limit_s=$1; shift
    t_end=$(( $(date +%s) + limit_s ))
    while :; do
        bad=""
        for s in "$@"; do
            c=$($COMPOSE ps -q "$s" 2>/dev/null | head -n 1)
            h=""; [ -z "$c" ] || h=$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$c" 2>/dev/null)
            [ "$h" = healthy ] || { bad="$s (${h:-not created})"; break; }
        done
        [ -n "$bad" ] || return 0
        [ "$(date +%s)" -lt "$t_end" ] || { KIT_UNHEALTHY=$bad; echo "$bad"; return 1; }
        sleep 3
    done
}

# The services that are not healthy now, with their state, comma-separated
# (for a failure message when "up" itself fails on a dependency).
kit_not_healthy() { # SERVICE...
    out=""
    for s in "$@"; do
        c=$($COMPOSE ps -aq "$s" 2>/dev/null | head -n 1)
        h=""; [ -z "$c" ] || h=$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$c" 2>/dev/null)
        [ "$h" = healthy ] || out="${out:+$out, }$s (${h:-not created})"
    done
    echo "$out"
}

# Set CONTINGENCY_TAG in the settings file, in place (its owner and mode
# kept); the earlier file is kept as FILE.before-VALUE.
kit_set_tag() { # VALUE
    cp -p "$KIT_ENV" "$KIT_ENV.before-$1"
    sed "s/^\([[:space:]]*CONTINGENCY_TAG[[:space:]]*=\).*/\1$1/" "$KIT_ENV" > "$KIT_ENV.tmp.$$"
    cat "$KIT_ENV.tmp.$$" > "$KIT_ENV"
    rm -f "$KIT_ENV.tmp.$$"
    TAG=$1
}

# The installation folder of the running appliance (the kit it was started
# from), read from its admin container; empty if none.
kit_running_dir() {
    docker ps -a --filter "label=com.docker.compose.project=$PROJECT" --filter label=com.docker.compose.service=admin \
        --format '{{.Label "com.docker.compose.project.working_dir"}}' 2>/dev/null | head -n 1
}
