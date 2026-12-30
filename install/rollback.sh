#!/bin/sh
# rollback.sh (ticket E5-09): return an appliance to the release of THIS kit
# (the earlier release, whose images upgrade.sh kept on the host), with the
# backup taken before the upgrade. docs/UPGRADE.md, section 3.
#
#   sh /opt/contingency-<old>/install/rollback.sh --env FILE --from BACKUP [options]
#
#   --env FILE        the settings file (CONTINGENCY_TAG is set back to this
#                     kit's release; the earlier file kept as FILE.before-<old>)
#   --from BACKUP     the backup taken before the upgrade (a folder
#                     contingency-backup-<time>, of this kit's release)
#   --keep-mail       restore the configuration, the keys and the webmail
#                     database only, and KEEP the mail volume as it is now
#                     (the queue too): the mail that arrived after the backup
#                     is kept. Only when the two releases have the same Postfix
#                     and Dovecot versions (their release-manifest.txt; the
#                     release notes say so), else refused
#   --replace-queue   when the two releases' Postfix versions differ, the
#                     queue must come back from the backup too: the messages
#                     queued since the backup are then lost from the appliance
#                     (kept in the safety copy), and those relayed to main
#                     since the backup are relayed again (duplicates in main).
#                     Refused without this option. With the same Postfix the
#                     queue is always kept as it is (nothing lost, nothing
#                     sent twice)
#   --decrypt FILE    the passphrase file of an encrypted backup
#   --bundle BUNDLE   this release's bundle, if its images are no longer on
#                     the host
#   --safety-dir DIR  where restore.sh puts the safety copy of each volume it
#                     replaces (default /var/tmp/contingency-rollback-<time>)
#   --timeout SEC     the longest wait for the services (default 300)
#   --dry-run         check and print the plan; change nothing
#
# What a full rollback (without --keep-mail) loses: the mailbox copies of the
# messages that arrived after the backup (the mail volume goes back to the
# backup). The queue is kept when both releases have the same Postfix, so
# the copies for main still reach it. Keep the window short.
#
# Exit status: 0 rolled back and verified; 1 a step failed; 2 usage;
# 3 refused before anything changed.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
env_file=""; from=""; keep_mail=0; replace_queue=0; decrypt=""; bundle=""; safety=""; timeout=300; dry=0
usage() { sed -n '2,33p' "$0" | sed 's/^# \{0,1\}//'; }
while [ $# -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?}; shift 2 ;;
        --from) from=${2:?}; shift 2 ;;
        --keep-mail) keep_mail=1; shift ;;
        --replace-queue) replace_queue=1; shift ;;
        --decrypt) decrypt=${2:?}; shift 2 ;;
        --bundle) bundle=${2:?}; shift 2 ;;
        --safety-dir) safety=${2:?}; shift 2 ;;
        --timeout) timeout=${2:?}; shift 2 ;;
        --dry-run) dry=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done
{ [ -n "$env_file" ] && [ -r "$env_file" ] && [ -n "$from" ]; } || { usage >&2; exit 2; }
env_file=$(cd "$(dirname "$env_file")" && pwd)/$(basename "$env_file")
from=$(cd "$from" && pwd)
# shellcheck source=install/lib/common.sh
. "$here/lib/common.sh"
kit_init "$env_file"
refuse() { echo "REFUSED: $*"; echo "nothing was changed"; exit 3; }
failed() { echo "FAILED: $*"; echo "the backup $from is unchanged; fix the cause and run this again"; exit 1; }
t0=$(date +%s)
say_t() { printf '%s %s\n' "$(date -u +%H:%M:%S)" "$*"; }

old=$(kit_release)
[ -n "$old" ] || refuse "this kit has no release-manifest.txt: run the rollback from the earlier release's kit"
current=$TAG
[ -r "$from/MANIFEST" ] || refuse "$from is not a backup (no MANIFEST)"
brel=$(sed -n 's/^release=//p' "$from/MANIFEST")
[ "$brel" = "$old" ] || refuse "the backup is of release $brel, this kit is release $old: use the kit of release $brel, or the backup taken before the upgrade"
grep -qx "project=$PROJECT" "$from/MANIFEST" || refuse "the backup is not of the project \"$PROJECT\""
say_t "rollback of \"$PROJECT\" from release $current to release $old, with the backup $from"

cur_dir=$(kit_running_dir)
cur_manifest=${cur_dir:+$cur_dir/release-manifest.txt}
same_upstream() { # NAME: the same version in the running release and this one
    a=$(sed -n "s/^upstream.$1=//p" "$cur_manifest" 2>/dev/null); b=$(sed -n "s/^upstream.$1=//p" "$KIT_DIR/release-manifest.txt")
    [ -n "$a" ] && [ "$a" = "$b" ] && [ "$a" != unknown ]
}
# The queue: kept when Postfix is the same (its messages are still to be
# delivered: restoring the older queue would lose the newer ones and relay
# some twice), else restored from the backup only with --replace-queue.
restore_args=""
if same_upstream postfix; then
    parts=config,keys,mail,webmail
    say_t "the queue is kept as it is (the same Postfix in both releases): nothing queued is lost or sent twice"
elif [ "$replace_queue" = 1 ]; then
    parts=config,keys,mail,queue,webmail
    restore_args=--replace-queued
    say_t "WARNING: the queue comes back from the backup (--replace-queue): the messages queued since the backup are lost from the appliance (kept in the safety copy), and some may be relayed to main twice"
else
    refuse "Postfix differs between release $current and release $old (or the running release's manifest cannot be found): the queue cannot be kept; give --replace-queue to restore it from the backup (read --help: what that loses)"
fi
if [ "$keep_mail" = 1 ]; then
    { same_upstream dovecot && same_upstream postfix; } \
        || refuse "--keep-mail: Postfix or Dovecot differs between release $current and release $old (their manifests): the mail format may differ; roll back without --keep-mail"
    parts=$(printf '%s' "$parts" | sed 's/,mail,/,/')
    say_t "keeping the mail volume too (the same Postfix and Dovecot in both releases)"
fi
say_t "restoring: $parts"

# The images of this release.
missing=""
for ref in $(kit_images); do docker image inspect "$ref" >/dev/null 2>&1 || missing="$missing $ref"; done
if [ -n "$missing" ] && [ -z "$bundle" ]; then
    refuse "the images of release $old are no longer on this host:$missing (give --bundle with its bundle)"
fi
(cd "$KIT_DIR" && sh "$here/restore.sh" --env "$env_file" --compose "$KIT_DIR/compose.release.yaml" --from "$from" --verify-only ${decrypt:+--decrypt "$decrypt"}) >/dev/null 2>&1 \
    || refuse "the backup $from does not pass its check (restore.sh --verify-only)"
if [ "$dry" = 1 ]; then
    say_t "DRY RUN: would stop the appliance, set CONTINGENCY_TAG=$old, restore $parts from the backup (a safety copy of each volume first), start release $old and verify"
    exit 0
fi

if [ -n "$missing" ]; then
    sh "$here/bundle/load-bundle.sh" --env "$env_file" "$bundle" || failed "the bundle was refused"
fi
say_t "stop"
$COMPOSE stop || failed "the stop failed"
kit_set_tag "$old"
say_t "CONTINGENCY_TAG=$old (the earlier settings: $env_file.before-$old)"
[ -n "$safety" ] || safety=/var/tmp/contingency-rollback-$(date -u +%Y%m%dT%H%M%SZ)
say_t "restore (safety copies in $safety)"
(cd "$KIT_DIR" && sh "$here/restore.sh" --env "$env_file" --compose "$KIT_DIR/compose.release.yaml" --from "$from" \
    --parts "$parts" --target same --replace --safety-dir "$safety" --no-start $restore_args ${decrypt:+--decrypt "$decrypt"}) \
    || failed "the restore failed (restore.sh above; the safety copies are in $safety)"
say_t "start release $old"
$COMPOSE up -d --remove-orphans admin || failed "admin does not start"
kit_wait_healthy "$timeout" admin >/dev/null || failed "admin of release $old is not healthy"
# shellcheck disable=SC2086  # SERVICES is a list
$COMPOSE up -d --remove-orphans || failed "the services do not start; not healthy: $(kit_not_healthy $SERVICES)"
# shellcheck disable=SC2086 # the list of services
kit_wait_healthy "$timeout" $SERVICES >/dev/null || failed "$KIT_UNHEALTHY is not healthy after ${timeout}s"
say_t "verify-install.sh"
sh "$here/verify-install.sh" --env "$env_file" > "/tmp/rollback-verify.$$" 2>&1 \
    || { awk '/^FAIL/ {f = 1; print; next} /^ +->/ && f {print; next} {f = 0}' "/tmp/rollback-verify.$$"; rm -f "/tmp/rollback-verify.$$"; failed "the verification failed (above)"; }
tail -n 1 "/tmp/rollback-verify.$$"; rm -f "/tmp/rollback-verify.$$"
say_t "ROLLED BACK to release $old and verified in $(( $(date +%s) - t0 )) s"
[ "$keep_mail" = 1 ] || say_t "the mailboxes are those of the backup: the copies that arrived after it are no longer in them (docs/UPGRADE.md, section 3)"
say_t "the safety copies of the replaced volumes are in $safety: remove them when you are sure"
