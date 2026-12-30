#!/bin/sh
# upgrade.sh (ticket E5-09): upgrade an installed appliance to the release of
# THIS kit (the folder this script is in). The procedure, and what to do when
# it fails: docs/UPGRADE.md.
#
#   sh /opt/contingency-<new>/install/upgrade.sh --env FILE --backup-dir DIR [options]
#
#   --env FILE            the settings file (CONTINGENCY_TAG is the installed
#                         release; it is set to the new one, the earlier file
#                         kept as FILE.before-<new>)
#   --backup-dir DIR      where the backups are (backup.sh --dest): the newest
#                         complete backup of the installed release must be
#                         younger than --max-backup-age
#   --max-backup-age MIN  default 60 minutes
#   --take-backup         take that backup now (backup.sh --dest DIR), with
#   --backup-args "ARGS"  for example "--encrypt /root/backup-pass" (the keys
#                         are refused unencrypted unless
#                         "--allow-unencrypted-keys")
#   --no-backup-check     upgrade WITHOUT a recent backup (no rollback is then
#                         possible to the state before the upgrade): refused
#                         unless you also give --i-have-no-backup
#   --bundle BUNDLE       load the new images from the release's offline
#                         bundle; otherwise they are pulled by digest
#   --timeout SEC         the longest wait for the services (default 300)
#   --verify-args "ARGS"  more options for verify-install.sh
#   --report FILE         also write the report to FILE
#   --dry-run             run the checks and print the plan; change nothing
#
# Steps (docs/UPGRADE.md numbers them 2 to 7):
#   2. readiness (preflight.sh --upgrade): the installation exists and the
#      upgrade from its release is supported (else: refused, naming the
#      intermediate release)
#   3. the backup: recent, complete, of the installed release, checksums good
#   4. the new images: loaded or pulled BEFORE anything stops; the old ones
#      stay on the host (a rollback needs them; nothing is ever removed)
#   5. an orderly stop (volumes kept)
#   6. the new release starts: admin first (it migrates the state if the
#      schema changed, after its own safety copy), then the others
#   7. verify-install.sh
# On a failure the appliance is left as it is, and the report gives the
# rollback command (rollback.sh of the earlier release's kit).
#
# Exit status: 0 upgraded and verified; 1 a step failed after the stop
# (roll back); 2 usage; 3 refused before anything changed.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
env_file=""; backup_dir=""; max_age=60; take=0; backup_args=""; no_check=0; no_backup_ok=0
bundle=""; timeout=300; verify_args=""; report=""; dry=0
usage() { sed -n '2,42p' "$0" | sed 's/^# \{0,1\}//'; }
while [ $# -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?}; shift 2 ;;
        --backup-dir) backup_dir=${2:?}; shift 2 ;;
        --max-backup-age) max_age=${2:?}; shift 2 ;;
        --take-backup) take=1; shift ;;
        --backup-args) backup_args=${2?}; shift 2 ;;
        --no-backup-check) no_check=1; shift ;;
        --i-have-no-backup) no_backup_ok=1; shift ;;
        --bundle) bundle=${2:?}; shift 2 ;;
        --timeout) timeout=${2:?}; shift 2 ;;
        --verify-args) verify_args=${2?}; shift 2 ;;
        --report) report=${2:?}; shift 2 ;;
        --dry-run) dry=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done
{ [ -n "$env_file" ] && [ -r "$env_file" ]; } || { echo "--env FILE: a readable settings file" >&2; exit 2; }
[ -n "$backup_dir" ] || [ "$no_check" = 1 ] || { echo "--backup-dir DIR is required (or --no-backup-check)" >&2; exit 2; }
case "$max_age$timeout" in *[!0-9]*) echo "--max-backup-age and --timeout take whole numbers" >&2; exit 2 ;; esac
env_file=$(cd "$(dirname "$env_file")" && pwd)/$(basename "$env_file")
# shellcheck source=install/lib/common.sh
. "$here/lib/common.sh"
kit_init "$env_file"

log=$(mktemp "${TMPDIR:-/tmp}/contingency-upgrade.XXXXXX")
trap 'rm -f "$log"' EXIT
note() { printf '%s %s\n' "$(date -u +%H:%M:%S)" "$*" | tee -a "$log"; }
finish() { # RC
    if [ -n "$report" ]; then
        { echo "# upgrade.sh report, $(date -u +%Y-%m-%dT%H:%M:%SZ)"; cat "$log"; } > "$report"
        chmod 600 "$report" 2>/dev/null || true
    fi
    exit "$1"
}
refuse() { note "REFUSED: $*"; note "nothing was changed"; finish 3; }

new=$(kit_release)
from=$TAG
[ -n "$new" ] || refuse "this kit has no release-manifest.txt: it is not a release kit"
note "upgrade of \"$PROJECT\" from release $from to release $new (kit $KIT_DIR)"

# ---- 2. readiness ----------------------------------------------------------------
[ -n "$(docker volume ls -q --filter "name=^${PROJECT}_config\$")" ] || refuse "no installation of \"$PROJECT\" on this host: use install.sh"
old_dir=$(kit_running_dir)
note "step 2: readiness (preflight.sh --upgrade)"
if ! sh "$here/preflight.sh" --env "$env_file" --upgrade --no-outside ${bundle:+--bundle "$bundle"} > "$log.pre" 2>&1; then
    awk '/^FAIL/ {f = 1; print; next} /^ +->/ && f {print; next} {f = 0}' "$log.pre" | tee -a "$log"
    rm -f "$log.pre"
    refuse "the readiness check found a FAIL (above)"
fi
grep -E '^(PASS|WARN|UNKNOWN) +release' "$log.pre" | tee -a "$log" || true
rm -f "$log.pre"

# ---- 3. the backup ---------------------------------------------------------------
backup=""
if [ "$no_check" = 1 ]; then
    [ "$no_backup_ok" = 1 ] || refuse "--no-backup-check also needs --i-have-no-backup"
    note "WARNING ********************************************************************"
    note "WARNING  NO BACKUP CHECK: if this upgrade fails, the state from before it"
    note "WARNING  cannot be restored. Stop now (Ctrl-C) unless you accept that."
    note "WARNING ********************************************************************"
    [ "$dry" = 1 ] || sleep 10
else
    if [ "$take" = 1 ]; then
        note "step 3: taking the backup (backup.sh --dest $backup_dir)"
        if [ "$dry" = 1 ]; then
            note "  would run: backup.sh --dest $backup_dir $backup_args"
        else
            # shellcheck disable=SC2086
            (cd "$KIT_DIR" && sh "$here/backup.sh" --env "$env_file" --compose "$KIT_DIR/compose.release.yaml" --dest "$backup_dir" $backup_args) >> "$log" 2>&1 \
                || refuse "the backup failed (the report has its output)"
        fi
    fi
    note "step 3: the backup (newer than $max_age minutes, release $from, every part)"
    now=$(date +%s)
    # The backups, newest first (their names hold no space: backup.sh).
    # shellcheck disable=SC2045
    for m in $(ls -1dt "$backup_dir"/contingency-backup-*/MANIFEST 2>/dev/null); do
        age=$(( (now - $(stat -c %Y "$m")) / 60 ))
        [ "$age" -le "$max_age" ] || break
        grep -qx "project=$PROJECT" "$m" || continue
        grep -qx "release=$from" "$m" || continue
        parts=$(sed -n 's/^parts=//p' "$m")
        ok=1; for p in config keys mail queue webmail; do case " $parts " in *" $p "*) ;; *) ok=0 ;; esac; done
        [ "$ok" = 1 ] || continue
        backup=$(dirname "$m"); break
    done
    [ -n "$backup" ] || refuse "no complete backup of release $from younger than $max_age minutes in $backup_dir: take one (--take-backup, or backup.sh), then run this again"
    decrypt=""
    if grep -q '^encrypted=gpg' "$backup/MANIFEST"; then
        decrypt=$(printf '%s\n' "$backup_args" | sed -n 's/.*--encrypt  *\([^ ]*\).*/\1/p')
        [ -n "$decrypt" ] || note "  (an encrypted backup: its checksums are checked, its contents at a restore)"
    fi
    (cd "$KIT_DIR" && sh "$here/restore.sh" --env "$env_file" --compose "$KIT_DIR/compose.release.yaml" --from "$backup" --verify-only ${decrypt:+--decrypt "$decrypt"}) > "$log.v" 2>&1 \
        || { tail -n 5 "$log.v" | tee -a "$log"; rm -f "$log.v"; refuse "the backup $backup does not pass its check (above)"; }
    rm -f "$log.v"
    note "  backup: $backup"
fi

# ---- 4. the new images, before anything stops --------------------------------------
note "step 4: the images of release $new"
# (docker ps shortens an image named by digest: the configuration has it all.)
old_images=$(for c in $(docker ps -aq --filter "label=com.docker.compose.project=$PROJECT"); do
    docker inspect -f '{{index .Config.Labels "com.docker.compose.service"}}={{.Config.Image}}' "$c"; done | LC_ALL=C sort)
if [ "$dry" = 1 ]; then
    [ -z "$bundle" ] || sh "$here/bundle/load-bundle.sh" --check "$bundle" >> "$log" 2>&1 || refuse "the bundle was refused"
    note "  would load or pull: $(kit_images | tr '\n' ' ')"
else
    if [ -n "$bundle" ]; then
        sh "$here/bundle/load-bundle.sh" --env "$env_file" "$bundle" >> "$log" 2>&1 || refuse "the bundle was refused (the report has why)"
    fi
    for ref in $(kit_images); do
        docker image inspect "$ref" >/dev/null 2>&1 && continue
        docker pull -q "$ref" >/dev/null 2>&1 || refuse "cannot get $ref (offline: give --bundle)"
    done
    note "  every image of release $new is on this host"
fi
note "  the images of release $from stay on this host for a rollback:"
printf '%s\n' "$old_images" | sed 's/^/    /' | tee -a "$log" >/dev/null

if [ "$dry" = 1 ]; then
    note "DRY RUN: would set CONTINGENCY_TAG=$new, stop the appliance (volumes kept), start release $new (admin first), and run verify-install.sh"
    finish 0
fi

rollback_hint() {
    note "ROLL BACK (docs/UPGRADE.md, section 3), from the kit of release $from:"
    note "  sh ${old_dir:-/path/to/contingency-$from}/install/rollback.sh --env $env_file --from ${backup:-BACKUP}"
}
failed() { note "FAILED: $*"; rollback_hint; finish 1; }

# ---- 5. stop ---------------------------------------------------------------------
kit_set_tag "$new"
note "step 5: CONTINGENCY_TAG=$new (the earlier settings: $env_file.before-$new); orderly stop"
t_stop=$(date +%s)
$COMPOSE stop >> "$log" 2>&1 || failed "the stop failed"

# ---- 6. start ----------------------------------------------------------------------
note "step 6: start release $new: admin first"
$COMPOSE up -d --remove-orphans admin >> "$log" 2>&1 || failed "admin of release $new does not start"
if ! kit_wait_healthy "$timeout" admin >/dev/null; then
    $COMPOSE logs --no-color --tail 20 admin 2>&1 | grep -v -i 'setup code' | sed 's/^/    /' | tee -a "$log" >/dev/null
    failed "admin of release $new is not healthy after ${timeout}s (its log is in the report; a state migration that failed says so there)"
fi
migr=$($COMPOSE logs --no-color admin 2>/dev/null | grep -E "migrated to the schema|cannot be used" | tail -n 1 || true)
[ -z "$migr" ] || note "  admin: ${migr#*| }"
# shellcheck disable=SC2086  # SERVICES is a list
$COMPOSE up -d --remove-orphans >> "$log" 2>&1 ||
    failed "the services of release $new do not start; not healthy: $(kit_not_healthy $SERVICES)"
# shellcheck disable=SC2086 # the list of services
if ! kit_wait_healthy "$timeout" $SERVICES >/dev/null; then
    failed "$KIT_UNHEALTHY is not healthy after ${timeout}s"
fi
t_up=$(date +%s)
note "  every service is healthy: the appliance was stopped for $((t_up - t_stop)) s (port 25 refused connections meanwhile; senders retry)"

# ---- 7. verify -------------------------------------------------------------------
note "step 7: verify-install.sh"
# shellcheck disable=SC2086
if ! sh "$here/verify-install.sh" --env "$env_file" $verify_args > "$log.vi" 2>&1; then
    awk '/^FAIL/ {f = 1; print; next} /^ +->/ && f {print; next} {f = 0}' "$log.vi" | tee -a "$log"; rm -f "$log.vi"
    failed "the verification of release $new failed (above)"
fi
tail -n 1 "$log.vi" | tee -a "$log" >/dev/null; rm -f "$log.vi"
note "UPGRADED from release $from to release $new and verified"
note "  keep the backup $backup, and the images of release $from, until you are sure; remove the old images then (docs/UPGRADE.md, section 4)"
finish 0
