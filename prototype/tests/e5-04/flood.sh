#!/bin/bash
# flood.sh (ticket E5-04, step 11): connection floods are limited, and normal
# use works again right after. Runs in the E5-04 test client on the host
# network, like port25-matrix.sh. Prints a Markdown report.
set -u
target=${1:-127.0.0.1:2525}
host=${target%:*}
port=${target##*:}
here=$(dirname "$0")
bad=0
send() {
    swaks --server "$target" --ehlo mx.sender.test --from sender@sender.test --to alice@client.test \
        --h-Subject "E5-04 flood $1" >/dev/null 2>&1 && echo accepted || echo refused
}
check() { # what expected got
    local m=PASS; [ "$2" = "$3" ] || { m=FAIL; bad=$((bad + 1)); }
    echo "- $m $1: expected $2, got $3"
}
echo "# Connection floods ($target), $(date -u '+%Y-%m-%d %H:%M UTC')"
echo
echo "Limits: smtpd_client_connection_rate_limit = 60 per second,"
echo "smtpd_client_connection_count_limit = 50 per client."
echo
echo '```'
burst=$(perl "$here/flood.pl" "$host" "$port" burst 300)
echo "$burst"
echo '```'
case "$burst" in *"421 x"*) got=limited ;; *) got="not limited" ;; esac
check "a burst of 300 connections as fast as possible" limited "$got"
sleep 2
check "a normal message 2 seconds later" accepted "$(send after-burst)"
echo
echo '```'
hold=$(perl "$here/flood.pl" "$host" "$port" hold 55 6)
echo "$hold"
echo '```'
case "$hold" in *"220 x50"*"421 x5"*) got="50 held, the rest refused" ;; *) got=other ;; esac
check "55 connections held open (6 per second)" "50 held, the rest refused" "$got"
case "$hold" in *"are held: 421"*) got=refused ;; *) got=accepted ;; esac
check "one more connection while 50 are held" refused "$got"
sleep 2
check "a normal message after the connections are released" accepted "$(send after-hold)"
echo
echo "Unexpected results: $bad"
exit "$bad"
