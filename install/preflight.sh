#!/bin/sh
# preflight.sh (Epic 5): the readiness check of a host. Read-only: it changes
# nothing on the host.
#
#   install/preflight.sh --env .env --only-config
#
# --only-config checks the install-time settings file (ticket E5-01). The
# host checks (Docker version, socket group, disk, time) come with E5-08.
#
# Exit code: 0 ready (warnings may be printed), 1 a problem must be fixed,
# 2 wrong usage.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
env_file=.env
only_config=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?--env needs a file}; shift 2 ;;
        --only-config) only_config=1; shift ;;
        -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
        *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
    esac
done

if [ "$only_config" != 1 ]; then
    echo "only --only-config is available in this version (the host checks come with ticket E5-08)" >&2
    exit 2
fi

# shellcheck source=install/lib/validate.sh
. "$here/lib/validate.sh"

echo "Checking the settings in $env_file"
validate_env_file "$env_file"
echo "$VALIDATE_ERRORS error(s), $VALIDATE_WARNINGS warning(s)"
if [ "$VALIDATE_ERRORS" -gt 0 ]; then
    echo "NOT READY: fix the errors above, then run this check again."
    exit 1
fi
echo "The settings are ready."
