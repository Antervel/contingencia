#!/bin/sh
# reach.sh (ticket E5-05, step 9): which service ports each appliance
# container can open, probed from inside its own network namespace (a helper
# container joins it, so the appliance images need no tools). "1.1.1.1" stands
# for any outside address.
#   sh prototype/tests/e5-05/reach.sh [PROJECT]     (from the repository root)
project=${1:-contingencia-release}
targets="admin:8080 imap:143 imap:24 imap:12345 dkim:8892 mta:25 mta:587 webmail:80"
outside="1.1.1.1:443 1.1.1.1:53"
printf '%-8s' from; for t in $targets $outside; do printf ' %-12s' "$t"; done; echo
for svc in admin imap dkim mta webmail; do
    cid=$(docker ps -q --filter "label=com.docker.compose.project=$project" \
        --filter "label=com.docker.compose.service=$svc" | head -n 1)
    [ -n "$cid" ] || { echo "$svc: not running"; continue; }
    line=$(MSYS_NO_PATHCONV=1 docker run --rm --network "container:$cid" --entrypoint sh \
        contingency-e504-client -c '
        for t in '"$targets $outside"'; do
            h=${t%:*}; p=${t##*:}
            if [ "$h" = '"$svc"' ]; then r=self
            elif timeout 3 bash -c "exec 3<>/dev/tcp/$h/$p" 2>/dev/null; then r=open
            else r=-; fi
            printf " %-12s" "$r"
        done')
    printf '%-8s%s\n' "$svc" "$line"
done
