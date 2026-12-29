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

# The images of the release (the four built ones at TAG, and the webmail
# image pinned by digest in the definition).
kit_images() {
    for i in $IMAGES; do echo "ghcr.io/antervel/contingencia/$i:$TAG"; done
    sed -n 's/^ *image: \(roundcube\/roundcubemail@sha256:[0-9a-f]*\).*/\1/p' "$KIT_DIR/compose.release.yaml"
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
