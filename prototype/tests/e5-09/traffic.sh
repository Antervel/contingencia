#!/bin/sh
# traffic.sh (ticket E5-09, test only): runs on a test host. Sends one message
# to port 25 about every half second until DIR/stop exists. Like a sending
# server, it retries a refused message every second until it is accepted, so
# a message is never given up (nor sent twice once accepted).
#
#   sh traffic.sh RUN DIR [RCPT]   (in the background)
#
# DIR/log: one line per attempt: "<id> ok|refused <uptime seconds> <attempt>".
# Each message has the Message-ID <RUN-N@traffic.test> and the subject
# "traffic RUN-N", for counting the copies in the mailbox afterwards.
run=$1; dir=$2; rcpt=${3:-alice@client.test}
mkdir -p "$dir"
: > "$dir/log"
rm -f "$dir/stop" "$dir/finished"
up() { cut -d' ' -f1 /proc/uptime; }
i=0
while [ ! -e "$dir/stop" ]; do
    i=$((i + 1)); id="$run-$i"
    printf 'From: %s\r\nTo: %s\r\nSubject: traffic %s\r\nMessage-ID: <%s@traffic.test>\r\n\r\nmessage %s\r\n' \
        "$rcpt" "$rcpt" "$id" "$id" "$id" > "$dir/msg"
    n=0
    while :; do
        n=$((n + 1))
        if curl -s --max-time 15 --ssl --insecure --url smtp://127.0.0.1:25 \
            --mail-from "$rcpt" --mail-rcpt "$rcpt" -T "$dir/msg" >/dev/null 2>&1; then
            echo "$id ok $(up) $n" >> "$dir/log"; break
        fi
        echo "$id refused $(up) $n" >> "$dir/log"
        sleep 1
    done
    sleep 0.5
done
echo "$i" > "$dir/finished"
