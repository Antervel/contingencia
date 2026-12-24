#!/bin/sh
# outbound-watch.sh (ticket E5-05, steps 1 and 7): watch every connection the
# appliance containers open during a run (the connection tracker's NEW
# events), with the template's outbound restriction loaded in the engine's
# firewall (RESTRICT_OUTBOUND=yes; container rules only, the engine host's own
# INPUT is not touched).
#
#   sh prototype/tests/e5-05/outbound-watch.sh start [ENV_FILE]
#   ... run the suite ...
#   sh prototype/tests/e5-05/outbound-watch.sh stop
#   sh prototype/tests/e5-05/outbound-watch.sh report
#
# Output: prototype/tests/output/e5-05/watch/ (conntrack.log, ipmap.log,
# rules-after.txt, drops.txt, report.txt). On Docker Desktop the "engine host"
# is its Linux VM (external interface eth0).
set -u
cd "$(dirname "$0")/../../.." || exit 1
OUT=prototype/tests/output/e5-05/watch
export MSYS_NO_PATHCONV=1
src=$(pwd -W 2>/dev/null || pwd)

fwc() { docker exec e505-fw sh /src/install/firewall/contingency-firewall.sh --conf /tmp/firewall.conf "$@"; }

case "${1:-}" in
    start)
        env_file=${2:-install/test.env}
        mkdir -p "$OUT"
        resolver=$(docker run --rm alpine:3.20 sed -n 's/^nameserver //p' /etc/resolv.conf | head -n 1)
        docker rm -f e505-fw e505-conntrack e505-ipmap >/dev/null 2>&1
        docker run -d --name e505-fw --net host --privileged -v "$src:/src:ro" alpine:3.20 \
            sh -c 'apk add -q iptables >/dev/null && touch /tmp/ready && exec sleep infinity' >/dev/null
        until docker exec e505-fw test -e /tmp/ready 2>/dev/null; do sleep 1; done
        docker exec -i e505-fw sh -c 'cat > /tmp/firewall.conf' <<EOF
ENV_FILE=/src/$env_file
EXT_IF=eth0
MGMT_NET=192.0.2.0/29
HOST_INPUT=no
RESTRICT_OUTBOUND=yes
RESOLVERS="$resolver"
DROP_OTHER_FORWARD=no
LOG_DROPS=yes
EOF
        fwc apply || exit 1
        docker run -d --name e505-conntrack --net host --privileged alpine:3.20 \
            sh -c 'apk add -q conntrack-tools >/dev/null && exec conntrack -E -e NEW -o timestamp' >/dev/null
        docker run -d --name e505-ipmap -v /var/run/docker.sock:/var/run/docker.sock docker:28.3.3-cli \
            sh -c 'while :; do date +%s; docker ps -q | xargs -r docker inspect -f "{{.Name}} {{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}"; sleep 5; done' >/dev/null
        echo "watching (resolver $resolver); stop with: $0 stop"
        ;;
    stop)
        mkdir -p "$OUT"
        docker logs e505-conntrack > "$OUT/conntrack.log" 2>&1
        docker logs e505-ipmap > "$OUT/ipmap.log" 2>&1
        docker exec e505-fw iptables -n -v -L CT-DOCKER > "$OUT/rules-after.txt" 2>&1
        docker exec e505-fw iptables -n -v -L CT-DROP >> "$OUT/rules-after.txt" 2>&1
        docker run --rm --privileged alpine:3.20 dmesg 2>/dev/null | grep 'contingency-drop' > "$OUT/drops.txt"
        fwc remove
        docker rm -f e505-fw e505-conntrack e505-ipmap >/dev/null
        echo "stopped; $(wc -l < "$OUT/conntrack.log") events, $(wc -l < "$OUT/drops.txt") logged drops"
        ;;
    report)
        # Map each address to the container names it had; summarize the NEW
        # connections by source container, destination and port.
        awk '
            FNR == NR {
                if ($1 ~ /^[0-9]+$/) next
                n = $1; sub(/^\//, "", n); sub(/^contingencia-release-/, "", n); sub(/-1$/, "", n)
                for (i = 2; i <= NF; i++) if (!(($i) in name) || index(name[$i], n) == 0)
                    name[$i] = (($i) in name) ? name[$i] "|" n : n
                next
            }
            /\[NEW\]/ {
                proto = ""; s = ""; d = ""; dp = ""
                for (i = 1; i <= NF; i++) {
                    if ($i == "tcp" || $i == "udp" || $i == "icmp") { if (proto == "") proto = $i }
                    if ($i ~ /^src=/ && s == "") s = substr($i, 5)
                    else if ($i ~ /^dst=/ && d == "") d = substr($i, 5)
                    else if ($i ~ /^dport=/ && dp == "") dp = substr($i, 7)
                }
                sn = (s in name) ? name[s] : s
                dn = (d in name) ? name[d] : d
                key = sn " -> " dn ":" dp "/" proto
                count[key]++
            }
            END { for (k in count) printf "%6d  %s\n", count[k], k }
        ' "$OUT/ipmap.log" "$OUT/conntrack.log" | sort -k2 > "$OUT/report.txt"
        cat "$OUT/report.txt"
        ;;
    *) sed -n '2,16p' "$0"; exit 2 ;;
esac
