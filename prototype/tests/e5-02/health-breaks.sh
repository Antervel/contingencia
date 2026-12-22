#!/bin/sh
# Ticket E5-02, step 3 (hypothesis P2): every health check tells the truth.
#
# For each container, break the service in different ways while the container
# keeps running, and show that the health check goes unhealthy, then repair
# it and show that it returns to healthy. Two measurements per break:
#   - the health check script run at once (exit status and message);
#   - the Docker health status, polled until it changes (real intervals).
#
# Runs against the release stack with its test overlay (a signing domain with
# a key is needed for the dkim key break):
#   COMPOSE="docker compose --env-file install/test.env -f compose.release.yaml -f compose.test-overlay.yaml" \
#   PROJECT=contingencia-release sh prototype/tests/e5-02/health-breaks.sh [break-name ...]
#
# Output: one table row per break on standard output (Markdown).

set -u
: "${COMPOSE:?set COMPOSE to the docker compose command of the stack}"
: "${PROJECT:?set PROJECT to the compose project name}"
WAIT=${WAIT:-150}

cid() { echo "$PROJECT-$1-1"; }

status() { docker inspect --format '{{.State.Health.Status}}' "$(cid "$1")" 2>/dev/null; }

check_now() {
    case "$1" in
        admin) docker exec "$(cid admin)" /usr/local/bin/admin healthcheck 2>&1 | tail -n 1 ;;
        webmail) if docker exec "$(cid webmail)" sh -c "curl -fsS --max-time 5 http://127.0.0.1/ | grep -q 'name=\"_user\"'" >/dev/null 2>&1; then echo ok; else echo "unhealthy: no login form"; fi ;;
        *) docker exec "$(cid "$1")" /usr/local/bin/healthcheck 2>&1 | tail -n 1 ;;
    esac
}

# Wait until the Docker health status is $2; print the seconds it took.
wait_status() {
    start=$(date +%s)
    while :; do
        s=$(status "$1")
        now=$(date +%s)
        if [ "$s" = "$2" ]; then
            echo $((now - start))
            return 0
        fi
        if [ $((now - start)) -ge "$WAIT" ]; then
            echo "timeout($s)"
            return 1
        fi
        sleep 1
    done
}

in_admin() { docker exec "$(cid admin)" sh -c "$1"; }
# --privileged (E5-03): root in a hardened container may not change files of
# other users (no FOWNER); the exec gets every capability, the container not.
in_c() { docker exec --privileged "$(cid "$1")" sh -c "$2"; }

# Send signal $2 to the processes of container $1 whose command line starts
# with $3 (no pkill: not every image has it; the shell doing it never matches).
sig() {
    # --privileged: since E5-03 root in the container has no KILL, so it
    # cannot signal processes of other users; the exec itself gets every
    # capability (the container keeps its own).
    docker exec --privileged "$(cid "$1")" sh -c 'for p in /proc/[0-9]*; do c=$(tr "\000" " " < "$p/cmdline" 2>/dev/null); case "$c" in "$2"*) kill -"$1" "${p#/proc/}" 2>/dev/null;; esac; done; true' sh "$2" "$3"
}

G=/data/config/generated

break_cmd() {
    case "$1" in
        admin-invalid-state) in_admin "cp /data/config/mail.toml /tmp/mail.toml.bak && echo 'not = [valid' >> /data/config/mail.toml" ;;
        admin-missing-file) in_admin "mv $G/postfix/transport /tmp/transport.bak" ;;
        admin-frozen) docker kill -s STOP "$(cid admin)" >/dev/null ;;
        imap-missing-users) in_admin "mv $G/dovecot/users /tmp/users.bak" ;;
        imap-auth-frozen) sig imap STOP dovecot/auth ;;
        imap-master-frozen) docker kill -s STOP "$(cid imap)" >/dev/null; sig imap STOP dovecot/imap-login ;;
        dkim-missing-key) in_admin "for f in /data/dkim-keys/*/*.key; do [ -f \"\$f\" ] && mv \"\$f\" \"\$f.bak\"; done; true" ;;
        dkim-frozen) docker kill -s STOP "$(cid dkim)" >/dev/null ;;
        mta-missing-table) in_admin "mv $G/postfix/relay_recipients /tmp/relay_recipients.bak" ;;
        mta-malformed-table) in_admin "cp $G/postfix/transport /tmp/transport.bak && echo client.test >> $G/postfix/transport" ;;
        mta-frozen) sig mta STOP smtpd; docker kill -s STOP "$(cid mta)" >/dev/null ;;
        webmail-frozen) sig webmail STOP apache2 ;;
        webmail-db-unreadable) in_c webmail "chmod 000 /var/roundcube/db/sqlite.db" ;;
        *) echo "unknown break $1" >&2; return 2 ;;
    esac
}

repair_cmd() {
    case "$1" in
        admin-invalid-state) in_admin "cp /tmp/mail.toml.bak /data/config/mail.toml" ;;
        admin-missing-file) in_admin "mv /tmp/transport.bak $G/postfix/transport" ;;
        admin-frozen) docker kill -s CONT "$(cid admin)" >/dev/null ;;
        imap-missing-users) in_admin "mv /tmp/users.bak $G/dovecot/users" ;;
        imap-auth-frozen) sig imap CONT dovecot/auth ;;
        imap-master-frozen) sig imap CONT dovecot/imap-login; docker kill -s CONT "$(cid imap)" >/dev/null ;;
        dkim-missing-key) in_admin "for f in /data/dkim-keys/*/*.key.bak; do [ -f \"\$f\" ] && mv \"\$f\" \"\${f%.bak}\"; done; true" ;;
        dkim-frozen) docker kill -s CONT "$(cid dkim)" >/dev/null ;;
        mta-missing-table) in_admin "mv /tmp/relay_recipients.bak $G/postfix/relay_recipients" ;;
        mta-malformed-table) in_admin "cp /tmp/transport.bak $G/postfix/transport" ;;
        mta-frozen) docker kill -s CONT "$(cid mta)" >/dev/null; sig mta CONT smtpd ;;
        webmail-frozen) sig webmail CONT apache2 ;;
        webmail-db-unreadable) in_c webmail "chmod 600 /var/roundcube/db/sqlite.db" ;;
    esac
}

container_of() { echo "${1%%-*}"; }

ALL="admin-invalid-state admin-missing-file admin-frozen imap-missing-users imap-auth-frozen imap-master-frozen dkim-missing-key dkim-frozen mta-missing-table mta-malformed-table mta-frozen webmail-frozen webmail-db-unreadable"
[ "$#" -gt 0 ] && ALL="$*"

echo "| Break | Container | Check at once | To unhealthy (s) | Check after repair | To healthy (s) |"
echo "|---|---|---|---|---|---|"
for b in $ALL; do
    c=$(container_of "$b")
    if [ "$(status "$c")" != "healthy" ]; then
        wait_status "$c" healthy >/dev/null
    fi
    break_cmd "$b" >/dev/null 2>&1
    sleep 2
    first=$(check_now "$c" 2>/dev/null | tr "|" "/")
    down=$(wait_status "$c" unhealthy)
    repair_cmd "$b" >/dev/null 2>&1
    sleep 2
    after=$(check_now "$c" 2>/dev/null | tr '|' '/')
    up=$(wait_status "$c" healthy)
    echo "| $b | $c | ${first:-no answer} | $down | $after | $up |"
done
