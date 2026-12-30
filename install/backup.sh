#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: the single-quoted strings are commands for the helper container,
#  expanded there.)
# backup.sh (ticket E5-06): back up the appliance's volumes into one dated,
# owner-only folder, with a manifest and checksums of every file. Decisions
# and tests: docs/FINDINGS-E5.md (E5-06); the procedure: docs/OPERATOR-GUIDE.md.
#
#   sh install/backup.sh --dest DIR [options]
#
#   --dest DIR             where to write (a new folder contingency-backup-<time>
#                          is created in it; nothing in DIR is ever deleted)
#   --parts LIST           comma-separated parts (default: all):
#                          config, keys, mail, queue, webmail
#   --encrypt FILE         encrypt every archive with gpg (AES-256, symmetric)
#                          using the passphrase in FILE (keep FILE apart from
#                          the backups: whoever has both can sign mail as the
#                          client's domains)
#   --allow-unencrypted-keys
#                          write the keys part without encryption (refused
#                          otherwise)
#   --no-stop-mta          do not stop mta; the queue part is then SKIPPED
#                          (the queue cannot be copied consistently while mta
#                          runs)
#   --stop-limit SEC       the longest a service stays stopped for a copy
#                          (default 300); the copy fails past it, and the
#                          service is restarted anyway
#   --env FILE             the settings file (default ./.env)
#   --compose FILE         the Compose file (default ./compose.release.yaml;
#                          when COMPOSE_FILE is set and --compose is not given,
#                          Compose uses COMPOSE_FILE)
#   --dry-run              print what would be done; change nothing
#
# How each part is made consistent:
#   config, keys  copied while running, only when the apply journal shows no
#                 apply or reconcile in progress; checked again after the copy
#                 (an apply in between: copied again, up to 3 times)
#   mail          copied during a short stop of imap and webmail (a message
#                 read or moved during a live copy could be missed); copies
#                 that arrive meanwhile wait in the queue
#   queue         copied during a short stop of mta (port 25 refuses
#                 connections meanwhile; senders retry)
#   webmail       the webmail database, copied while webmail is stopped
# Every service this script stops is started again when it exits, also after
# an error or an interruption.
#
# Exit status: 0 done; 1 a copy failed; 2 refused (an unsafe or impossible
# request; nothing was changed); 64 a usage error.

set -eu
umask 077
# Git Bash (tests on Windows): pass container paths to docker unchanged.
export MSYS_NO_PATHCONV=1

DEST=""
PARTS="config,keys,mail,queue,webmail"
ENCRYPT=""
ALLOW_PLAIN_KEYS=0
STOP_MTA=1
STOP_LIMIT=300
ENV_FILE=./.env
COMPOSE_YAML=""
DRY_RUN=0

usage() { sed -n '2,46p' "$0"; }
die() { echo "backup: $*" >&2; exit 2; }
say() { echo "backup: $*"; }

while [ "$#" -gt 0 ]; do
    case "$1" in
        --dest) DEST="${2:?}"; shift 2 ;;
        --parts) PARTS="${2:?}"; shift 2 ;;
        --encrypt) ENCRYPT="${2:?}"; shift 2 ;;
        --allow-unencrypted-keys) ALLOW_PLAIN_KEYS=1; shift ;;
        --no-stop-mta) STOP_MTA=0; shift ;;
        --stop-limit) STOP_LIMIT="${2:?}"; shift 2 ;;
        --env) ENV_FILE="${2:?}"; shift 2 ;;
        --compose) COMPOSE_YAML="${2:?}"; shift 2 ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "backup: unknown argument $1 (see --help)" >&2; exit 64 ;;
    esac
done

[ -n "$DEST" ] || { echo "backup: --dest is required (see --help)" >&2; exit 64; }
case "$STOP_LIMIT" in ''|*[!0-9]*) echo "backup: --stop-limit takes seconds" >&2; exit 64 ;; esac
[ -f "$ENV_FILE" ] || die "the settings file $ENV_FILE does not exist (--env)"

# ---- settings and parts ------------------------------------------------------

# A value from the settings file, without sourcing it (it may hold anything).
env_value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ENV_FILE" | tail -n 1 \
        | sed 's/^"\(.*\)"$/\1/; s/^'"'"'\(.*\)'"'"'$/\1/'
}
# As Compose does: a variable of the shell wins over the settings file.
PROJECT=${COMPOSE_PROJECT_NAME:-$(env_value COMPOSE_PROJECT_NAME)}
TAG=${CONTINGENCY_TAG:-$(env_value CONTINGENCY_TAG)}
[ -n "$PROJECT" ] || die "COMPOSE_PROJECT_NAME is not set in $ENV_FILE"
[ -n "$TAG" ] || die "CONTINGENCY_TAG is not set in $ENV_FILE"
# The helper that reads and writes the volumes: the appliance's own imap image
# (GNU tar, coreutils), so a backup needs nothing that is not installed.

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

SELECTED=""
for p in $(printf '%s' "$PARTS" | tr ',' ' '); do
    case "$p" in
        config|keys|mail|queue|webmail) SELECTED="$SELECTED $p" ;;
        *) echo "backup: unknown part $p (config, keys, mail, queue, webmail)" >&2; exit 64 ;;
    esac
done
has() { case " $SELECTED " in *" $1 "*) return 0 ;; esac; return 1; }

if has queue && [ "$STOP_MTA" = 0 ]; then
    say "WARNING: --no-stop-mta: the queue part is SKIPPED (it cannot be copied while mta runs)"
    SELECTED=$(printf '%s' "$SELECTED" | sed 's/ queue//')
fi
[ -n "$SELECTED" ] || die "no part to back up"

if has keys && [ -z "$ENCRYPT" ]; then
    if [ "$ALLOW_PLAIN_KEYS" = 0 ]; then
        die "refused: the keys part holds the DKIM private keys; give --encrypt FILE, or --allow-unencrypted-keys if this backup is protected otherwise (docs/SECURITY.md)"
    fi
    echo "backup: ************************************************************" >&2
    echo "backup: WARNING: the DKIM PRIVATE KEYS are written UNENCRYPTED." >&2
    echo "backup: Anyone who reads this backup can sign mail as the client's" >&2
    echo "backup: domains. Protect it, or use --encrypt (docs/SECURITY.md)." >&2
    echo "backup: ************************************************************" >&2
fi
if [ -n "$ENCRYPT" ]; then
    [ -r "$ENCRYPT" ] || die "the passphrase file $ENCRYPT is not readable"
    [ -s "$ENCRYPT" ] || die "the passphrase file $ENCRYPT is empty"
    command -v gpg >/dev/null 2>&1 || die "--encrypt needs gpg on this host"
fi
command -v docker >/dev/null 2>&1 || die "docker is not installed"
command -v sha256sum >/dev/null 2>&1 || die "sha256sum is not installed"

# ---- helpers -----------------------------------------------------------------

# Run a shell command in a throwaway container with one volume at /v:
#   helper [-i] VOLUME|- ro|rw COMMAND   ("-": no volume)
# The helper image carries the Compose labels of the imap service (images built
# by Compose do): they are blanked, so that nothing takes a helper for the
# service (finding E5-06-F1). No network, a read-only root, only the
# capabilities needed to read and write
# files of any owner and keep their owners.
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

encrypt_to() {
    gpg --batch --yes --quiet --pinentry-mode loopback --passphrase-file "$ENCRYPT" \
        --symmetric --cipher-algo AES256 --compress-algo none --output "$1"
}
decrypt_stdin() {
    gpg --batch --quiet --pinentry-mode loopback --passphrase-file "$ENCRYPT" --decrypt
}

# The last line of the apply journal (empty when there is none).
journal_tail() {
    helper "$(volume_of config)" ro 'tail -n 1 /v/journal 2>/dev/null || true'
}
# Idle: the last journal line ends an apply or a reconcile (or there is none).
journal_idle() {
    case "$(printf '%s\n' "$1" | awk '{print $3}')" in
        ""|end|reconciled) return 0 ;;
    esac
    return 1
}

STOPPED=""
restart_stopped() {
    for s in $STOPPED; do
        say "starting $s again"
        $COMPOSE start "$s" >/dev/null 2>&1 || echo "backup: ERROR: could not start $s: start it by hand ($COMPOSE start $s)" >&2
    done
    STOPPED=""
}
trap 'rc=$?; restart_stopped; exit $rc' EXIT
trap 'exit 1' INT TERM HUP

stop_service() {
    s=$1
    [ -n "$($COMPOSE ps -q --status running "$s" 2>/dev/null)" ] || return 0
    say "stopping $s"
    STOPPED="$s $STOPPED"
    $COMPOSE stop "$s" >/dev/null 2>&1 || { echo "backup: could not stop $s" >&2; return 1; }
}

# Copy one part: its volume into <part>.tar[.gpg]. Every part is copied while
# nothing writes to it, so any tar error fails it.
#   copy_part PART TIMEOUT
copy_part() {
    part=$1; limit=$2
    vol=$(volume_of "$part")
    ext=tar; [ -n "$ENCRYPT" ] && ext=tar.gpg
    archive="$BDIR/$part.$ext"
    say "copying $part ($vol)"
    status="$BDIR/.status-$part"
    if [ "${BACKUP_TEST_FAIL:-}" = "$part" ]; then
        # Test only (E5-06 acceptance: the services are restarted after a
        # failed copy). Never set in production.
        echo "backup: BACKUP_TEST_FAIL=$part: failing this copy on purpose" >&2
        return 1
    fi
    cmd="cd /v && timeout $limit tar --numeric-owner --sparse --warning=no-file-ignored -cf - ."
    if [ -n "$ENCRYPT" ]; then
        { helper "$vol" ro "$cmd"; echo $? > "$status"; } | encrypt_to "$archive"
    else
        { helper "$vol" ro "$cmd"; echo $? > "$status"; } > "$archive"
    fi
    rc=$(cat "$status"); rm -f "$status"
    if [ "$rc" != 0 ]; then
        echo "backup: the copy of $part failed (tar status $rc; 124 = over the time limit of ${limit}s)" >&2
        return 1
    fi
}

# The checksum of every file in the archive of a part (computed from the
# archive itself, so it matches what was copied; done after the services are
# started again) into files-<part>.sha256[.gpg]; its last line "# complete"
# says that the whole archive was read.
#   list_part PART
list_part() {
    part=$1
    vol=$(volume_of "$part")
    ext=tar; [ -n "$ENCRYPT" ] && ext=tar.gpg
    archive="$BDIR/$part.$ext"
    say "checksums of $part"
    sums="$BDIR/files-$part.sha256"
    listcmd='tar -xf - --to-command='"'"'printf "%s  %s\n" "$(sha256sum | cut -d" " -f1)" "$TAR_FILENAME"'"'"' && echo "# complete"'
    if [ -n "$ENCRYPT" ]; then
        decrypt_stdin < "$archive" | helper -i - ro "$listcmd" | encrypt_to "$sums.gpg"
        last=$(decrypt_stdin < "$sums.gpg" | tail -n 1)
        nfiles=$(decrypt_stdin < "$sums.gpg" | grep -vc '^#' || true)
    else
        helper -i - ro "$listcmd" < "$archive" > "$sums"
        last=$(tail -n 1 "$sums")
        nfiles=$(grep -vc '^#' "$sums" || true)
    fi
    [ "$last" = "# complete" ] || { echo "backup: the checksums of $part could not be computed" >&2; return 1; }
    bytes=$(wc -c < "$archive")
    {
        echo "part.$part.volume=$vol"
        echo "part.$part.archive=$part.$ext"
        echo "part.$part.bytes=$(printf '%s' "$bytes" | tr -d ' ')"
        echo "part.$part.files=$(printf '%s' "$nfiles" | tr -d ' ')"
    } >> "$BDIR/MANIFEST.parts"
}

# ---- checks before anything is done ------------------------------------------

for p in $SELECTED; do
    docker volume inspect "$(volume_of "$p")" >/dev/null 2>&1 \
        || die "the volume $(volume_of "$p") does not exist (is the project name $PROJECT right?)"
done
docker image inspect "$HELPER_IMAGE" >/dev/null 2>&1 \
    || die "the image $HELPER_IMAGE is not on this host (CONTINGENCY_TAG=$TAG)"

[ -d "$DEST" ] || { [ "$DRY_RUN" = 1 ] && say "(the folder $DEST would be created)"; } \
    || mkdir -p "$DEST" || die "cannot create $DEST"

# Free space: the sum of the volumes, plus 10% and 10 MB.
need_kb=10240
for p in $SELECTED; do
    kb=$(helper "$(volume_of "$p")" ro 'du -sk /v | cut -f1')
    need_kb=$((need_kb + kb + kb / 10))
done
if [ -d "$DEST" ]; then
    free_kb=$(df -Pk "$DEST" | awk 'NR == 2 {print $4}')
    [ "$free_kb" -ge "$need_kb" ] \
        || die "not enough free space in $DEST: ${free_kb} KB free, about ${need_kb} KB needed"
    count=$(find "$DEST" -maxdepth 1 -name 'contingency-backup-*' | wc -l)
    if [ "$count" -ge 10 ]; then
        say "note: $DEST already holds $count backups; this script never deletes any (retention is your decision)"
    fi
fi

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
BDIR="$DEST/contingency-backup-$STAMP"

if [ "$DRY_RUN" = 1 ]; then
    say "DRY RUN: nothing is changed"
    say "would write $BDIR (owner-only), about ${need_kb} KB"
    say "release $TAG, project $PROJECT, parts:$SELECTED"
    [ -n "$ENCRYPT" ] && say "would encrypt every archive with gpg (AES-256)"
    has config && say "would copy config and keys while running, when the journal shows no apply"
    has mail && say "would stop imap and webmail, copy mail, start them (limit ${STOP_LIMIT}s)"
    has webmail && say "would copy the webmail database while webmail is stopped"
    has queue && say "would stop mta, copy the queue, start mta (limit ${STOP_LIMIT}s)"
    say "would write MANIFEST, files-<part>.sha256 and SHA256SUMS"
    trap - EXIT
    exit 0
fi

mkdir "$BDIR"
chmod 700 "$BDIR"
: > "$BDIR/MANIFEST.parts"
say "writing $BDIR"
START=$(date +%s)

# ---- config and keys: while running, between applies ------------------------

STATE_LINE=""
if has config || has keys; then
    tries=0
    while :; do
        tries=$((tries + 1))
        waited=0
        before=$(journal_tail)
        while ! journal_idle "$before"; do
            [ "$waited" -lt 120 ] || die "an apply or reconcile has been running for 2 minutes (journal: $before); try again later"
            [ "$waited" = 0 ] && say "an apply is in progress; waiting for it to end"
            sleep 2; waited=$((waited + 2))
            before=$(journal_tail)
        done
        cp "$BDIR/MANIFEST.parts" "$BDIR/MANIFEST.parts.keep"
        if has config; then copy_part config 600; fi
        if has keys; then copy_part keys 600; fi
        after=$(journal_tail)
        if [ "$after" = "$before" ]; then
            rm -f "$BDIR/MANIFEST.parts.keep"
            STATE_LINE=$after
            if has config; then list_part config; fi
            if has keys; then list_part keys; fi
            break
        fi
        [ "$tries" -lt 3 ] || die "the state changed during three copies in a row; try again later"
        say "an apply ran during the copy; copying config and keys again"
        mv "$BDIR/MANIFEST.parts.keep" "$BDIR/MANIFEST.parts"
    done
fi

# ---- mail and the webmail database: imap and webmail stopped ----------------

if has mail || has webmail; then
    t0=$(date +%s)
    stop_service webmail
    if has mail; then
        stop_service imap
        copy_part mail "$STOP_LIMIT"
    fi
    if has webmail; then copy_part webmail "$STOP_LIMIT"; fi
    restart_stopped
    echo "window.mail_webmail_seconds=$(( $(date +%s) - t0 ))" >> "$BDIR/MANIFEST.parts"
    # The copies that arrived while imap was stopped wait in the queue with
    # Postfix's retry delay (minutes): ask for an attempt now.
    $COMPOSE exec -T mta postqueue -f >/dev/null 2>&1 || true
    if has mail; then list_part mail; fi
    if has webmail; then list_part webmail; fi
fi

# ---- queue: mta stopped ------------------------------------------------------

QUEUED=""
if has queue; then
    t0=$(date +%s)
    stop_service mta
    QUEUED=$(helper "$(volume_of queue)" ro 'find /v/incoming /v/active /v/deferred /v/hold /v/maildrop -type f 2>/dev/null | wc -l')
    copy_part queue "$STOP_LIMIT"
    restart_stopped
    echo "window.mta_seconds=$(( $(date +%s) - t0 ))" >> "$BDIR/MANIFEST.parts"
    list_part queue
fi

# ---- manifest and checksums ----------------------------------------------------

image_lines() {
    for s in admin imap dkim mta webmail; do
        id=$($COMPOSE ps -q "$s" 2>/dev/null | head -n 1)
        [ -n "$id" ] || { echo "image.$s=(not running)"; continue; }
        docker inspect --format "image.$s={{.Config.Image}} {{.Image}}" "$id"
    done
}
# The domains and their mailbox counts, and the state's checksum (used by
# restore.sh to refuse a queue restored onto a different state).
state_lines() {
    helper "$(volume_of config)" ro '
        [ -f /v/mail.toml ] || { echo "domains=0"; exit 0; }
        echo "state.sha256=$(cat /v/settings.toml /v/mail.toml 2>/dev/null | sha256sum | cut -d" " -f1)"
        sed -n "s/^schema_version = \([0-9]*\)/state.schema=\1/p" /v/settings.toml
        awk -F"\"" "/^domain = /{d=\$2; n[d]=0; o[++k]=d} /^local_part = /{n[d]++}
            END {print \"domains=\" k; for (i = 1; i <= k; i++) print \"domain=\" o[i] \" mailboxes=\" n[o[i]]}" /v/mail.toml'
}

{
    echo "# Contingency Mail Appliance backup (install/backup.sh, ticket E5-06)."
    echo "format=contingency-backup 1"
    echo "created=$STAMP"
    echo "project=$PROJECT"
    echo "release=$TAG"
    echo "parts=$(printf '%s' "$SELECTED" | sed 's/^ //')"
    echo "encrypted=$([ -n "$ENCRYPT" ] && echo gpg-aes256 || echo no)"
    echo "journal.last=$STATE_LINE"
    [ -n "$QUEUED" ] && echo "queue.files=$(printf '%s' "$QUEUED" | tr -d ' ')"
    if has config; then state_lines; fi
    image_lines
    cat "$BDIR/MANIFEST.parts"
    echo "seconds=$(( $(date +%s) - START ))"
} > "$BDIR/MANIFEST"
rm -f "$BDIR/MANIFEST.parts"

(cd "$BDIR" && sha256sum -- MANIFEST ./*.tar* ./files-* > SHA256SUMS)
chmod 600 "$BDIR"/*

say "done: $BDIR ($(du -sk "$BDIR" | cut -f1) KB, $(( $(date +%s) - START ))s)"
say "check it with: sh install/restore.sh --from $BDIR --verify-only"
