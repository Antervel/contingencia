#!/bin/sh
# dkim container entrypoint (Epic 2, ticket E2-01, hypothesis D1).
#
# The Debian package runs the milter in the foreground by itself
# (Milter.runmilter loops until SIGTERM/SIGINT), but it only speaks syslog, and
# the Debian base image ships no syslog daemon. So we start the tiny log
# forwarder (rsyslogd, writing to /dev/stdout, see /etc/rsyslog.conf) before the
# milter and then exec the milter as the container's main process, which keeps
# the milter in the foreground.
#
# Exception to "one service per container" (documented in docs/FINDINGS-E2.md):
# two processes run in this container - the milter (PID 1 after the exec below)
# and the rsyslogd log forwarder (its supervised child). The milter is the main
# process; rsyslogd is started before it and simply supervises the logs.
#
# Stale pid files from a previous run are removed before starting, because the
# base image keeps /run as a plain writable directory and the milter (pid file)
# and rsyslogd (pid file) refuse to start when a pid file already exists.

rm -f /run/dkimpy-milter/dkimpy-milter.pid /run/rsyslogd.pid

rsyslogd -n -f /etc/rsyslog.conf &

i=0
while [ ! -S /dev/log ]; do
    sleep 0.2
    i=$((i + 1))
    if [ "$i" -ge 100 ]; then
        break
    fi
done

# The start-up record (Epic 4, ticket E4-08): a copy of the key table the milter
# is about to load, the one it reads at start-up only. dkim-list reports the
# domains of this copy, so a table changed on disk after the start (a restart
# that did not happen) never counts as loaded.
conf=/config/generated/dkim/dkimpy-milter.conf
keytable=$(sed -n 's/^KeyTable[[:space:]][[:space:]]*//p' "$conf" 2>/dev/null | head -n 1)
mkdir -p /run/dkimpy-milter/loaded
if ! cp "${keytable:-/config/generated/dkim/keytable}" /run/dkimpy-milter/loaded/keytable 2>/dev/null; then
    : > /run/dkimpy-milter/loaded/keytable
fi

# No signing domain yet (a new installation before its first domain, ticket
# E5-01): the milter cannot read an empty key table and stops. It then starts
# without the key and signing tables, and signs nothing, which is what the
# empty state asks for.
if ! grep -q '[^[:space:]]' /run/dkimpy-milter/loaded/keytable; then
    grep -v -e '^KeyTable[[:space:]]' -e '^SigningTable[[:space:]]' "$conf" \
        > /run/dkimpy-milter/no-keys.conf
    conf=/run/dkimpy-milter/no-keys.conf
fi

exec /usr/bin/dkimpy-milter "$conf" -P /run/dkimpy-milter/dkimpy-milter.pid
