#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: the single-quoted strings are commands for the helper container,
#  expanded there.)
# restore.sh (ticket E5-06): restore a backup made by install/backup.sh into the
# appliance's volumes, then start the appliance and wait for its reconcile.
# Decisions and tests: docs/FINDINGS-E5.md (E5-06); the procedure:
# docs/OPERATOR-GUIDE.md.
#
#   sh install/restore.sh --from DIR [options]
#
#   --from DIR             the backup folder (contingency-backup-<time>)
#   --parts LIST           comma-separated parts to restore (default: all the
#                          backup holds): config, keys, mail, queue, webmail
#   --decrypt FILE         the passphrase file of an encrypted backup
#   --target clean|same    clean (default): a new host; every volume restored
#                          must be absent or empty. same: the host the backup
#                          came from, after a failure; a volume that holds data
#                          is replaced only with --replace
#   --replace              allow replacing volumes that hold data; a safety
#                          copy of each one is taken first (into --safety-dir)
#   --safety-dir DIR       where the safety copies go (default: ./restore-safety)
#   --allow-version-mismatch
#                          restore a backup of an OLDER release than the one
#                          configured (a newer one is always refused)
#   --allow-state-mismatch restore a queue without the configuration it was
#                          taken with (refused otherwise: see below)
#   --replace-queued       restore the queue over one that still holds
#                          messages (refused otherwise: see below); they are in
#                          the safety copy. A rollback of a release whose
#                          Postfix differs needs it (rollback.sh, E5-09)
#   --verify-only          check the backup (checksums of the archives and of
#                          every file in them) and stop
#   --no-start             restore, but do not start the appliance
#   --env FILE             the settings file (default ./.env)
#   --compose FILE         the Compose file (default ./compose.release.yaml;
#                          when COMPOSE_FILE is set and --compose is not given,
#                          Compose uses COMPOSE_FILE)
#   --dry-run              check everything, print what would be done, change
#                          nothing
#
# What it refuses (exit 2, nothing changed):
#   - a damaged or incomplete backup (a checksum differs, a part is missing);
#   - a backup of another release (see --allow-version-mismatch);
#   - a volume that holds data, or a running appliance, without --target same
#     and --replace;
#   - a queue restored onto a configuration other than the one it was backed up
#     with (its messages could be delivered by rules they were not accepted
#     under), and a queue restored onto a queue that still holds messages (the
#     same messages could be delivered twice).
# The keys are restored byte for byte, never generated: the DNS records stay
# valid. Order: config and keys, then mail, then queue, then webmail.
#
# Exit status: 0 done; 1 a step failed (see the message; the safety copies are
# kept); 2 refused; 64 a usage error.

set -eu
umask 077
export MSYS_NO_PATHCONV=1

FROM=""
PARTS=""
DECRYPT=""
TARGET=clean
REPLACE=0
SAFETY_DIR=./restore-safety
ALLOW_VERSION=0
REPLACE_QUEUED=0
ALLOW_STATE=0
VERIFY_ONLY=0
NO_START=0
ENV_FILE=./.env
COMPOSE_YAML=""
DRY_RUN=0

usage() { sed -n '2,50p' "$0"; }
die() { echo "restore: $*" >&2; exit 2; }
fail() { echo "restore: FAILED: $*" >&2; exit 1; }
say() { echo "restore: $*"; }

while [ "$#" -gt 0 ]; do
    case "$1" in
        --from) FROM="${2:?}"; shift 2 ;;
        --parts) PARTS="${2:?}"; shift 2 ;;
        --decrypt) DECRYPT="${2:?}"; shift 2 ;;
        --target) TARGET="${2:?}"; shift 2 ;;
        --replace) REPLACE=1; shift ;;
        --safety-dir) SAFETY_DIR="${2:?}"; shift 2 ;;
        --allow-version-mismatch) ALLOW_VERSION=1; shift ;;
        --allow-state-mismatch) ALLOW_STATE=1; shift ;;
        --replace-queued) REPLACE_QUEUED=1; shift ;;
        --verify-only) VERIFY_ONLY=1; shift ;;
        --no-start) NO_START=1; shift ;;
        --env) ENV_FILE="${2:?}"; shift 2 ;;
        --compose) COMPOSE_YAML="${2:?}"; shift 2 ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "restore: unknown argument $1 (see --help)" >&2; exit 64 ;;
    esac
done
[ -n "$FROM" ] || { echo "restore: --from is required (see --help)" >&2; exit 64; }
case "$TARGET" in clean|same) ;; *) echo "restore: --target is clean or same" >&2; exit 64 ;; esac
[ -d "$FROM" ] || die "$FROM is not a folder"
if [ ! -f "$FROM/MANIFEST" ] || [ ! -f "$FROM/SHA256SUMS" ]; then
    die "$FROM has no MANIFEST or SHA256SUMS: not a backup of install/backup.sh"
fi
[ -f "$ENV_FILE" ] || die "the settings file $ENV_FILE does not exist (--env)"
command -v docker >/dev/null 2>&1 || die "docker is not installed"

manifest() { sed -n "s/^$1=//p" "$FROM/MANIFEST" | head -n 1; }
env_value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ENV_FILE" | tail -n 1 \
        | sed 's/^"\(.*\)"$/\1/; s/^'"'"'\(.*\)'"'"'$/\1/'
}
PROJECT=${COMPOSE_PROJECT_NAME:-$(env_value COMPOSE_PROJECT_NAME)}
TAG=${CONTINGENCY_TAG:-$(env_value CONTINGENCY_TAG)}
[ -n "$PROJECT" ] || die "COMPOSE_PROJECT_NAME is not set in $ENV_FILE"
[ -n "$TAG" ] || die "CONTINGENCY_TAG is not set in $ENV_FILE"
if [ -n "$COMPOSE_YAML" ]; then
    COMPOSE="docker compose --env-file $ENV_FILE -f $COMPOSE_YAML"
elif [ -n "${COMPOSE_FILE:-}" ]; then
    COMPOSE="docker compose --env-file $ENV_FILE"
else
    COMPOSE="docker compose --env-file $ENV_FILE -f compose.release.yaml"
fi
# The helper's image (E5-09: a release pins its images by digest): the one the
# imap container runs, else the definition's, else the tag.
HELPER_IMAGE=$(docker inspect -f '{{.Config.Image}}' "$(docker ps -aq --filter "label=com.docker.compose.project=$PROJECT" --filter label=com.docker.compose.service=imap | head -n 1)" 2>/dev/null)
[ -n "$HELPER_IMAGE" ] || HELPER_IMAGE=$($COMPOSE config --images 2>/dev/null | grep '/imap[:@]' | head -n 1)
[ -n "$HELPER_IMAGE" ] || HELPER_IMAGE="ghcr.io/antervel/contingencia/imap:$TAG"

volume_of() {
    case "$1" in
        config) echo "${PROJECT}_config" ;;
        keys) echo "${PROJECT}_dkim-keys" ;;
        mail) echo "${PROJECT}_mail" ;;
        queue) echo "${PROJECT}_queue" ;;
        webmail) echo "${PROJECT}_webmail-db" ;;
    esac
}
# The Compose name of each volume (for its labels).
compose_volume_of() {
    case "$1" in keys) echo dkim-keys ;; webmail) echo webmail-db ;; *) echo "$1" ;; esac
}

# Run a shell command in a throwaway container with one volume at /v (as in
# backup.sh, labels blanked as there): helper [-i] VOLUME|- ro|rw COMMAND
# ("-": no volume).
helper() {
    interactive=""
    if [ "$1" = -i ]; then interactive=-i; shift; fi
    mount="-v $1:/v:$2"
    [ "$1" = - ] && mount=""
    # shellcheck disable=SC2086 # $mount is empty or two words
    docker run --rm $interactive --network none --user 0:0 \
        --cap-drop ALL --cap-add CHOWN --cap-add DAC_OVERRIDE \
        --cap-add DAC_READ_SEARCH --cap-add FOWNER \
        --security-opt no-new-privileges --read-only --tmpfs /tmp:size=16m \
        --label contingency.backup-helper=1 \
        --label com.docker.compose.project= --label com.docker.compose.service= \
        $mount --entrypoint sh "$HELPER_IMAGE" -c "$3"
}
decrypt_stdin() {
    gpg --batch --quiet --pinentry-mode loopback --passphrase-file "$DECRYPT" --decrypt
}
# The content of a backup file (decrypted when needed) on standard output.
read_file() {
    if [ -n "$DECRYPT" ]; then decrypt_stdin < "$FROM/$1"; else cat "$FROM/$1"; fi
}

# ---- 1. the backup itself ----------------------------------------------------

[ "$(manifest format)" = "contingency-backup 1" ] || die "unknown backup format: $(manifest format)"
ENCRYPTED=$(manifest encrypted)
if [ "$ENCRYPTED" != no ]; then
    [ -n "$DECRYPT" ] || die "the backup is encrypted ($ENCRYPTED): give --decrypt FILE"
    [ -r "$DECRYPT" ] || die "the passphrase file $DECRYPT is not readable"
    command -v gpg >/dev/null 2>&1 || die "an encrypted backup needs gpg on this host"
    first=$(sed -n 's/^parts=\([a-z]*\).*/\1/p' "$FROM/MANIFEST")
    decrypt_stdin < "$FROM/files-$first.sha256.gpg" >/dev/null 2>&1 \
        || die "the backup cannot be decrypted with $DECRYPT (a wrong passphrase?)"
else
    DECRYPT=""
fi
docker image inspect "$HELPER_IMAGE" >/dev/null 2>&1 \
    || die "the image $HELPER_IMAGE is not on this host (CONTINGENCY_TAG=$TAG): load the release first"

AVAILABLE=$(manifest parts)
[ -n "$PARTS" ] || PARTS=$(printf '%s' "$AVAILABLE" | tr ' ' ',')
SELECTED=""
for p in config keys mail queue webmail; do
    case ",$PARTS," in
        *",$p,"*)
            case " $AVAILABLE " in
                *" $p "*) SELECTED="$SELECTED $p" ;;
                *) die "the backup has no $p part (it has: $AVAILABLE)" ;;
            esac ;;
    esac
done
for p in $(printf '%s' "$PARTS" | tr ',' ' '); do
    case "$p" in config|keys|mail|queue|webmail) ;; *) echo "restore: unknown part $p" >&2; exit 64 ;; esac
done
[ -n "$SELECTED" ] || die "no part to restore"
has() { case " $SELECTED " in *" $1 "*) return 0 ;; esac; return 1; }

say "backup $(manifest created) of $(manifest project), release $(manifest release), parts: $AVAILABLE"
say "checking the checksums of the archives"
(cd "$FROM" && sha256sum -c --quiet SHA256SUMS) || die "the backup is DAMAGED (a checksum differs): do not use it"
for p in $AVAILABLE; do
    a=$(manifest "part.$p.archive")
    if [ -z "$a" ] || [ ! -f "$FROM/$a" ]; then die "the backup is INCOMPLETE: the archive of $p is missing"; fi
    grep -q "[ *]\./$a\$" "$FROM/SHA256SUMS" || die "the backup is INCOMPLETE: $a is not in SHA256SUMS"
done

# The checksum list of a part (without its end marker).
sums_of() {
    f=files-$1.sha256; [ -n "$DECRYPT" ] && f=$f.gpg
    read_file "$f" | grep -v '^#'
}
# Check every file of each selected part against its list, from the archive
# itself (nothing is written).
say "checking every file in the archives"
for p in $SELECTED; do
    a=$(manifest "part.$p.archive")
    f=files-$p.sha256; [ -n "$DECRYPT" ] && f=$f.gpg
    [ "$(read_file "$f" | tail -n 1)" = "# complete" ] || die "the checksum list of $p is incomplete"
    got=$(read_file "$a" | helper -i - ro \
        'tar -xf - --to-command='"'"'printf "%s  %s\n" "$(sha256sum | cut -d" " -f1)" "$TAR_FILENAME"'"'"' | LC_ALL=C sort | sha256sum | cut -d" " -f1' 2>/dev/null) \
        || die "the archive of $p cannot be read (damaged, or a wrong passphrase)"
    want=$(sums_of "$p" | LC_ALL=C sort | sha256sum | cut -d" " -f1)
    [ "$got" = "$want" ] || die "the archive of $p does not match its checksum list: the backup is DAMAGED"
    say "  $p: $(manifest "part.$p.files") files OK"
done
if [ "$VERIFY_ONLY" = 1 ]; then
    say "the backup is complete and undamaged"
    exit 0
fi

# ---- 2. the release ----------------------------------------------------------

BREL=$(manifest release)
if [ "$BREL" != "$TAG" ]; then
    newest=$(printf '%s\n%s\n' "$BREL" "$TAG" | sort -V | tail -n 1)
    if [ "$newest" = "$BREL" ]; then
        die "the backup is of release $BREL, NEWER than the configured $TAG: install release $BREL first (its state may not be readable by $TAG)"
    fi
    [ "$ALLOW_VERSION" = 1 ] || die "the backup is of release $BREL, the configured release is $TAG: restore with release $BREL, or give --allow-version-mismatch (an older backup on a newer release)"
    say "WARNING: restoring a backup of release $BREL onto release $TAG (--allow-version-mismatch)"
fi

# ---- 3. the target -----------------------------------------------------------

# Whether a volume exists and holds any file.
volume_exists() { docker volume inspect "$1" >/dev/null 2>&1; }
volume_has_data() {
    volume_exists "$1" || return 1
    [ "$(helper "$1" ro 'find /v -mindepth 1 -print -quit | wc -l')" != 0 ]
}
# For the queue: whether messages are queued (not only the empty folders).
queue_messages() {
    volume_exists "$1" || { echo 0; return; }
    helper "$1" ro 'find /v/incoming /v/active /v/deferred /v/hold /v/maildrop -type f 2>/dev/null | wc -l' | tr -d ' '
}

RUNNING=$($COMPOSE ps -q --status running 2>/dev/null | wc -l | tr -d ' ')
OCCUPIED=""
for p in $SELECTED; do
    if volume_has_data "$(volume_of "$p")"; then OCCUPIED="$OCCUPIED $p"; fi
done
if [ -n "$OCCUPIED" ] || [ "$RUNNING" != 0 ]; then
    what="volumes that hold data:${OCCUPIED:- none}; running containers: $RUNNING"
    [ "$TARGET" = same ] || die "this is not a clean host ($what): use --target same --replace to replace them (a safety copy is taken first)"
    [ "$REPLACE" = 1 ] || die "the installation is in use ($what): give --replace to replace it (a safety copy is taken first)"
fi
if has queue; then
    n=$(queue_messages "$(volume_of queue)")
    if [ "$n" != 0 ] && [ "$REPLACE_QUEUED" = 1 ]; then
        say "WARNING: the queue on this host holds $n message files; they are replaced by the backup's (--replace-queued; the safety copy keeps them)"
    elif [ "$n" != 0 ]; then
        die "the queue on this host still holds $n message files: restoring the backup's queue could deliver the same messages twice. Let them be delivered (or move them away by hand) first"
    fi
    if ! has config && [ "$ALLOW_STATE" = 0 ]; then
        cur=""
        if volume_exists "$(volume_of config)"; then
            cur=$(helper "$(volume_of config)" ro 'cat /v/settings.toml /v/mail.toml 2>/dev/null | sha256sum | cut -d" " -f1')
        fi
        [ "$cur" = "$(manifest state.sha256)" ] \
            || die "the queue would be restored onto a configuration other than the one it was backed up with: restore config and keys too, or give --allow-state-mismatch"
    fi
fi

if [ "$DRY_RUN" = 1 ]; then
    say "DRY RUN: nothing is changed"
    say "target: $TARGET; project $PROJECT; release $TAG"
    [ "$RUNNING" != 0 ] && say "would stop the appliance ($RUNNING containers)"
    for p in $OCCUPIED; do say "would take a safety copy of $(volume_of "$p") into $SAFETY_DIR, then empty it"; done
    for p in $SELECTED; do say "would restore $p into $(volume_of "$p") and check every file"; done
    [ "$NO_START" = 1 ] || say "would start the appliance and wait for its reconcile"
    exit 0
fi

# ---- 4. restore --------------------------------------------------------------

START=$(date +%s)
STARTED_AT=$(date -u +%Y-%m-%dT%H:%M:%SZ)
if [ "$RUNNING" != 0 ]; then
    say "stopping the appliance"
    $COMPOSE stop >/dev/null 2>&1 || fail "could not stop the appliance"
fi

if [ -n "$OCCUPIED" ]; then
    SAFE="$SAFETY_DIR/safety-$(date -u +%Y%m%dT%H%M%SZ)"
    mkdir -p "$SAFE" || fail "cannot create $SAFE"
    chmod 700 "$SAFE"
    for p in $OCCUPIED; do
        say "safety copy of $(volume_of "$p") into $SAFE/$p.tar"
        helper "$(volume_of "$p")" ro 'cd /v && tar --numeric-owner --sparse --warning=no-file-ignored -cf - .' > "$SAFE/$p.tar" \
            || fail "the safety copy of $p failed; nothing was replaced"
    done
    (cd "$SAFE" && sha256sum -- ./*.tar > SHA256SUMS)
    say "safety copies kept in $SAFE (this script never deletes them)"
fi

T_EXTRACT=$(date +%s)
for p in $SELECTED; do
    vol=$(volume_of "$p")
    if ! volume_exists "$vol"; then
        # The labels Compose puts on the volumes it creates, so that it uses
        # this one as its own.
        docker volume create --label "com.docker.compose.project=$PROJECT" \
            --label "com.docker.compose.volume=$(compose_volume_of "$p")" "$vol" >/dev/null \
            || fail "cannot create the volume $vol"
    fi
    say "restoring $p into $vol"
    helper "$vol" rw 'find /v -mindepth 1 -delete' || fail "cannot empty $vol"
    # Times are kept: Postfix stores a deferred message's next retry as its
    # file's time, which is in the future (tar's warning about it is muted).
    read_file "$(manifest "part.$p.archive")" \
        | helper -i "$vol" rw 'tar --numeric-owner --same-owner --same-permissions --warning=no-timestamp -xf - -C /v' \
        || fail "the extraction of $p failed"
    sums_of "$p" | helper -i "$vol" ro 'cd /v && sha256sum -c --quiet --strict -' \
        || fail "a restored file of $p differs from the backup"
done
say "restored and checked in $(( $(date +%s) - T_EXTRACT ))s"

if [ "$NO_START" = 1 ]; then
    say "done (not started: --no-start)"
    exit 0
fi

# ---- 5. start, reconcile, verify ---------------------------------------------

T_START=$(date +%s)
say "starting the appliance"
$COMPOSE up -d --wait >/dev/null 2>&1 || say "note: not every container reported healthy in time; checking"
for s in admin imap dkim mta webmail; do
    st=$($COMPOSE ps --format '{{.Health}}' "$s" 2>/dev/null | head -n 1)
    [ "$st" = healthy ] || fail "$s is not healthy ($st): see $COMPOSE logs $s"
done
say "all containers healthy in $(( $(date +%s) - T_START ))s"

# The reconcile of the admin service at its start (E4-09): a "reconciled" line
# of the journal written after this restore began.
waited=0
line=""
while [ "$waited" -lt 180 ]; do
    line=$(helper "$(volume_of config)" ro "awk -v t=$STARTED_AT '\$2 >= t && \$3 == \"reconciled\"' /v/journal 2>/dev/null | tail -n 1")
    [ -n "$line" ] && break
    sleep 2; waited=$((waited + 2))
done
[ -n "$line" ] || fail "no reconcile of the admin service after the restore (see $COMPOSE logs admin)"
say "reconcile: $(printf '%s' "$line" | cut -d' ' -f4-)"

if [ -f install/verify-install.sh ]; then
    say "running install/verify-install.sh"
    sh install/verify-install.sh --env "$ENV_FILE" || fail "the verification found problems"
fi
say "done in $(( $(date +%s) - START ))s; check the Status page of the admin interface"
