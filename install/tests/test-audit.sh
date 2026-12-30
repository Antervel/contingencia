#!/bin/sh
# Ticket E5-03, step 14: the hardening audit fails for each deliberate break.
#
# Needs the production stack running (compose.release.yaml alone, no test
# overlay) and the compose command that started it:
#   COMPOSE="docker compose --env-file install/test.env -f compose.release.yaml" \
#   PROJECT=contingencia-release sh install/tests/test-audit.sh
#
# Each break is a temporary override file applied to one service; the audit
# must fail and name the container and the rule; the service is then put back
# and the audit must pass again. Exit status: the number of failed cases.
cd "$(dirname "$0")/../.." || exit 1
: "${COMPOSE:?set COMPOSE to the docker compose command of the running stack}"
: "${PROJECT:?set PROJECT to its project name}"
ENV_ARG=""
case "$COMPOSE" in *--env-file*) ENV_ARG="--env $(echo "$COMPOSE" | sed 's/.*--env-file \([^ ]*\).*/\1/')" ;; esac
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
fails=0

audit() {
    # shellcheck disable=SC2086
    sh install/audit-hardening.sh --project "$PROJECT" $ENV_ARG > "$TMP/audit.txt" 2>&1
}

# case <name> <service> <expected FAIL text> <override yaml>
case_break() {
    name=$1 svc=$2 expect=$3
    printf '%s\n' "$4" > "$TMP/override.yaml"
    # shellcheck disable=SC2086
    if ! $COMPOSE -f "$TMP/override.yaml" up -d --no-deps "$svc" > "$TMP/up.txt" 2>&1; then
        echo "FAIL: $name: the break could not be applied: $(tail -n 1 "$TMP/up.txt")"
        fails=$((fails + 1))
    elif audit; then
        echo "FAIL: $name: the audit passed with the break"
        fails=$((fails + 1))
    elif grep -q "^FAIL $expect" "$TMP/audit.txt"; then
        echo "PASS: $name: $(grep "^FAIL $expect" "$TMP/audit.txt" | head -n 1)"
    else
        echo "FAIL: $name: the audit failed, but not with '$expect':"
        grep '^FAIL' "$TMP/audit.txt" | head -n 3
        fails=$((fails + 1))
    fi
    # shellcheck disable=SC2086
    $COMPOSE up -d --no-deps "$svc" >/dev/null 2>&1
}

if audit; then
    echo "PASS: baseline: the audit passes on the running stack"
else
    echo "FAIL: baseline: the audit does not pass before the breaks:"
    grep '^FAIL' "$TMP/audit.txt"
    exit 1
fi

case_break "extra capability" webmail "webmail: capabilities are" '
services:
  webmail:
    cap_add: [NET_ADMIN]'

case_break "writable root" dkim "dkim: the root file system is writable" '
services:
  dkim:
    read_only: false'

case_break "extra mount" imap "imap: mounts differ" '
services:
  imap:
    volumes:
      - ./README.md:/extra/README.md:ro'

case_break "extra port" dkim "dkim: publishes" '
services:
  dkim:
    ports:
      - "127.0.0.1:18892:8892"'

case_break "socket in another container" mta "mta: has the Docker socket" '
services:
  mta:
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock'

case_break "privileged" dkim "dkim: runs privileged" '
services:
  dkim:
    privileged: true'

case_break "extra writable path" admin "admin: writable memory paths" '
services:
  admin:
    tmpfs:
      - /var/tmp'

case_break "webmail on the signing network (E5-05)" webmail "webmail: networks are" '
services:
  webmail:
    networks: [web, mailbox, signing]'

image=$(docker inspect --format '{{.Config.Image}}' "$(docker ps -q --filter "label=com.docker.compose.project=$PROJECT" --filter label=com.docker.compose.service=admin)")
# The name without its tag or digest (a release pins by digest: name@sha256:...).
case $image in *@*) base=${image%@*} ;; *) base=${image%:*} ;; esac
docker tag "$image" "$base:latest"
case_break "unpinned tag" admin "admin: image" "
services:
  admin:
    image: $base:latest"
docker rmi "$base:latest" >/dev/null 2>&1

if audit; then
    echo "PASS: restored: the audit passes again"
else
    echo "FAIL: restored: the audit still fails:"
    grep '^FAIL' "$TMP/audit.txt"
    fails=$((fails + 1))
fi
echo "failed cases: $fails"
exit "$fails"
