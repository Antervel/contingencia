#!/bin/sh
# lab.sh (ticket E5-05): the firewall lab. A Linux "host" (Docker in Docker,
# with its own kernel firewall tables) runs the production definition; outside
# machines with known source addresses scan it (lab/compose.lab.yaml).
#
#   sh prototype/tests/e5-05/lab.sh PHASE...        (from the repository root)
#
# Phases: up (build and start the lab, start the appliance in it), baseline,
# trap, template, breaks, internal, ipv6, reboot, outbound, down; "all" runs
# them in that order. Each phase prints its results and writes them to
# prototype/tests/output/e5-05/lab/PHASE.txt. Needs the release images
# (CONTINGENCY_TAG, default 0.0.0-local) in the local engine.
set -u
cd "$(dirname "$0")/../../.." || exit 1
LAB=prototype/tests/e5-05/lab
RT=$LAB/runtime
OUT=prototype/tests/output/e5-05/lab
TAG=${CONTINGENCY_TAG:-0.0.0-local}
H=203.0.113.10
export MSYS_NO_PATHCONV=1
mkdir -p "$OUT"

lc() { docker compose -f "$LAB/compose.lab.yaml" "$@"; }
# A command on the lab host (its shell is busybox sh).
on_host() { lc exec -T host sh -c "$*"; }
# A command on an outside machine.
on() { m=$1; shift; lc exec -T "$m" sh -c "$*"; }
outside_test() {
    m=$1; shift
    lc exec -T "$m" sh /src/test-from-outside.sh --web 8081 --admin 8080 "$@" "$H"
}
fw() { on_host "sh /lab/firewall/contingency-firewall.sh --conf /lab/firewall.conf $*"; }
appliance() { on_host "cd /lab && docker compose --env-file lab.env -f compose.release.yaml $*"; }

# The test pattern from the three outside sources; prints one summary line each.
pattern() {
    for spec in "mgmt:admin,ssh" "terminator:web" "stranger:"; do
        m=${spec%%:*}; a=${spec#*:}
        if [ -n "$a" ]; then r=$(outside_test "$m" --allowed "$a" "$@" 2>&1)
        else r=$(outside_test "$m" "$@" 2>&1); fi
        printf '%s\n' "$r" | sed "s/^/[$m] /"
    done
}

# A stand-in for the host's remote login (sshd) on port 22.
ssh_stand_in() {
    on_host "netstat -ltn | grep -q ':22 '" || \
        lc exec -d host socat TCP-LISTEN:22,fork,reuseaddr SYSTEM:'echo SSH-2.0-stand-in'
}

phase_up() {
    docker build -q -t contingency-e505-client -f "$LAB/client.Dockerfile" "$LAB" >/dev/null || return 1
    lc down -v >/dev/null 2>&1
    rm -rf "$RT"; mkdir -p "$RT/firewall" "$RT/tls" "$RT/secrets" "$RT/webmail"
    cp compose.release.yaml "$RT/"
    cp -r webmail/config webmail/config.inc.php webmail/apache-site.conf webmail/start.sh \
        webmail/php-contingency.ini "$RT/webmail/"
    cp install/firewall/contingency-firewall.sh install/firewall/test-from-outside.sh "$RT/firewall/"
    cp prototype/tls/appliance/mail.pem "$RT/tls/"
    cat > "$RT/lab.env" <<EOF
COMPOSE_PROJECT_NAME=contingencia
CONTINGENCY_TAG=$TAG
CONTINGENCY_INTERNAL_DOMAIN=copies.invalid
CONTINGENCY_PUBLIC_HOSTNAME=backup.client.test
CONTINGENCY_SMTP_BIND=$H:25
CONTINGENCY_WEBMAIL_BIND=$H:8081
CONTINGENCY_ADMIN_BIND=$H:8080
CONTINGENCY_TRUSTED_PROXY=203.0.113.20
DOCKER_GID=0
CONTINGENCY_TLS_CERT=/lab/tls/mail.pem
CONTINGENCY_TLS_KEY=/lab/tls/mail.pem
CONTINGENCY_TLS_DIR=/lab/tls
CONTINGENCY_SECRETS_DIR=/lab/secrets
EOF
    cat > "$RT/firewall.conf" <<'EOF'
ENV_FILE=/lab/lab.env
EXT_IF=eth0
MGMT_NET=203.0.113.0/29
SSH_PORT=22
HOST_INPUT=yes
EXTRA_INPUT=
RESTRICT_OUTBOUND=yes
RESOLVERS="203.0.113.40"
MAIN_ADDR=
MAIN_PORT=
DROP_OTHER_FORWARD=yes
LOG_DROPS=yes
EOF
    rm -f "$RT/firewall-at-boot"
    lc up -d --build --wait host mgmt terminator stranger internet || return 1
    # The test script is reachable on the outside machines.
    for m in mgmt terminator stranger; do
        lc cp "$RT/firewall/test-from-outside.sh" "$m:/src/test-from-outside.sh" 2>/dev/null || {
            on "$m" "mkdir -p /src"; lc cp "$RT/firewall/test-from-outside.sh" "$m:/src/test-from-outside.sh"; }
    done
    until on_host "docker info >/dev/null 2>&1"; do sleep 1; done
    for s in admin imap dkim mta; do
        docker save "ghcr.io/antervel/contingencia/$s:$TAG" | lc exec -T host docker load -q || return 1
    done
    appliance "up -d --wait" || return 1
    ssh_stand_in
    appliance "ps --format 'table {{.Name}}\t{{.Status}}\t{{.Ports}}'"
}

phase_baseline() {
    echo "=== Without any firewall rule: the published ports (docker compose ps), the listening sockets (ss)"
    appliance "ps --format 'table {{.Name}}\t{{.Ports}}'"
    on_host "netstat -ltnu 2>/dev/null || ss -ltnu"
    echo "=== The pattern from the three sources, no rules (webmail and admin answer everyone)"
    pattern
}

phase_trap() {
    echo "=== The trap: block the webmail port (8081) for the stranger with an ordinary INPUT rule"
    on_host "iptables -I INPUT 1 -s 203.0.113.99 -p tcp --dport 8081 -j DROP && iptables -n -v -L INPUT 1 --line-numbers | head -3"
    echo "--- the stranger tries the webmail port"
    if on stranger "nc -z -w 3 $H 8081"; then echo "RESULT: 8081 ANSWERS the stranger despite the INPUT rule (trap reproduced)"
    else echo "RESULT: 8081 does not answer the stranger (no trap on this host)"; fi
    on_host "iptables -n -v -L INPUT 1 | head -3"
    echo "--- packets counted by the INPUT rule (0: the packets never reached INPUT)"
    on_host "iptables -n -v -L INPUT | sed -n 3p"
    on_host "iptables -D INPUT -s 203.0.113.99 -p tcp --dport 8081 -j DROP"
    echo "=== The same block in DOCKER-USER (original destination port 8081)"
    on_host "iptables -I DOCKER-USER 1 -s 203.0.113.99 -p tcp -m conntrack --ctorigdstport 8081 --ctdir ORIGINAL -j DROP"
    if on stranger "nc -z -w 3 $H 8081"; then echo "RESULT: 8081 still answers the stranger"
    else echo "RESULT: 8081 is blocked for the stranger by the DOCKER-USER rule"; fi
    on_host "iptables -n -v -L DOCKER-USER 1 | head -3"
    on_host "iptables -D DOCKER-USER -s 203.0.113.99 -p tcp -m conntrack --ctorigdstport 8081 --ctdir ORIGINAL -j DROP"
}

phase_template() {
    echo "=== The template's rules (print), then apply"
    fw print
    fw apply
    fw show
    echo "=== The pattern from the three sources, with the rules, all TCP ports"
    pattern --full
    echo "=== UDP sample from the stranger"
    outside_test stranger --udp
}

# One probe: prints "open" or "closed". probe_from MACHINE HOST PORT
probe_from() {
    # </dev/null: exec would read the rest of the caller's pattern list.
    if on "$1" "nc -z -w 2 $2 $3" </dev/null >/dev/null 2>&1; then echo open; else echo closed; fi
}
# From inside an appliance container (its network namespace).
probe_in() {
    on_host "docker run --rm --network container:contingencia-$1-1 busybox:1.37 sh -c 'nc -z -w 2 $2 $3 && echo open || echo closed'" </dev/null 2>/dev/null | tail -n 1
}
# The quick pattern: "kind source target port expected" lines; prints the mismatches.
quick_pattern() {
    while read -r kind src host port want; do
        case "$kind" in
            out) got=$(probe_from "$src" "$host" "$port") ;;
            in) got=$(probe_in "$src" "$host" "$port") ;;
        esac
        [ "$got" = "$want" ] || echo "$src->$host:$port $got (expected $want)"
    done <<PATTERN
out mgmt $H 25 open
out mgmt $H 8080 open
out mgmt $H 8081 closed
out mgmt $H 22 open
out terminator $H 8081 open
out terminator $H 8080 closed
out terminator $H 22 closed
out stranger $H 25 open
out stranger $H 8081 closed
out stranger $H 8080 closed
out stranger $H 22 closed
out stranger $IMAP_IP 143 closed
out stranger $MTA_EDGE_IP 587 closed
in mta 203.0.113.40 25 open
in mta 203.0.113.40 53 open
in mta 203.0.113.40 80 closed
in webmail 203.0.113.40 443 closed
in webmail 203.0.113.40 25 closed
in admin 203.0.113.40 443 closed
PATTERN
}

routes() {
    nets=$(on_host "docker network ls -q --filter label=com.docker.compose.project=contingencia | xargs docker network inspect -f '{{range .IPAM.Config}}{{.Subnet}} {{end}}'")
    for n in $nets; do on stranger "ip route $1 $n via $H" >/dev/null 2>&1; done
}

breaks_round() {
    fw apply >/dev/null
    for chain in CT-DOCKER CT-INPUT; do
        n=$(on_host "iptables -S $chain | grep -c '^-A'")
        i=1
        while [ "$i" -le "$n" ]; do
            rule=$(on_host "iptables -S $chain | grep '^-A' | sed -n ${i}p")
            on_host "iptables -D $chain $i"
            r=$(quick_pattern)
            if [ -n "$r" ]; then verdict="DETECTED: $(printf '%s\n' "$r" | head -n 3 | tr '\n' ';')"
            else verdict="not visible"; fi
            echo "$chain $i: $rule -> $verdict"
            fw apply >/dev/null
            i=$((i + 1))
        done
    done
}

phase_breaks() {
    on_host "docker images -q busybox:1.37 | grep -q . || docker pull -q busybox:1.37 >/dev/null"
    IMAP_IP=$(on_host "docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' contingencia-imap-1")
    MTA_EDGE_IP=$(on_host "docker inspect -f '{{(index .NetworkSettings.Networks \"contingencia_edge\").IPAddress}}' contingencia-mta-1")
    routes replace
    fw apply >/dev/null
    echo "=== The quick pattern with every rule (no line: all as expected)"
    quick_pattern
    echo "=== Each rule removed in turn (DROP_OTHER_FORWARD=yes)"
    breaks_round
    echo "=== Each rule removed in turn (DROP_OTHER_FORWARD=no: the per-port drops alone)"
    sed -i 's/^DROP_OTHER_FORWARD=.*/DROP_OTHER_FORWARD=no/' "$RT/firewall.conf"
    breaks_round | grep '^CT-DOCKER'
    sed -i 's/^DROP_OTHER_FORWARD=.*/DROP_OTHER_FORWARD=yes/' "$RT/firewall.conf"
    fw apply >/dev/null
    routes del
}

phase_internal() {
    fw apply >/dev/null
    echo "=== The internal ports from the host itself, through its external address"
    for p in 24 143 12345 587 8892 2375 2376; do
        if on_host "nc -z -w 3 $H $p"; then echo "FAIL  $H:$p answers on the host"; else echo "PASS  $H:$p closed on the host"; fi
    done
    echo "--- the Docker API is a socket file only (no TCP listener)"
    on_host "netstat -ltn | grep -E ':(2375|2376) ' || echo 'PASS  no Docker API listener'"
    echo "=== From another machine with a route to the container networks through the host"
    nets=$(on_host "docker network ls -q --filter label=com.docker.compose.project=contingencia | xargs docker network inspect -f '{{.Name}} {{range .IPAM.Config}}{{.Subnet}}{{end}}'")
    printf '%s\n' "$nets"
    imap_ip=$(on_host "docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' contingencia-imap-1" | awk '{print $1}')
    mta_ips=$(on_host "docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' contingencia-mta-1")
    routes replace
    on stranger "ip route" </dev/null
    edge_ip=$(on_host "docker inspect -f '{{(index .NetworkSettings.Networks \"contingencia_edge\").IPAddress}}' contingencia-mta-1")
    if on stranger "nc -z -w 3 $edge_ip 25" </dev/null; then echo "INFO  $edge_ip:25 (the mta's published port, at its container address) answers the routed stranger"
    else echo "INFO  $edge_ip:25 (the mta's published port, at its container address) does not answer the routed stranger"; fi
    for port in 143 24 12345; do
        if on stranger "nc -z -w 3 $imap_ip $port" </dev/null; then echo "FAIL  $imap_ip:$port answers the stranger (routed)"; else echo "PASS  $imap_ip:$port closed for the stranger (routed)"; fi
    done
    for ip in $mta_ips; do
        if on stranger "nc -z -w 3 $ip 587"; then echo "FAIL  $ip:587 answers the stranger (routed)"; else echo "PASS  $ip:587 closed for the stranger (routed)"; fi
    done
    echo "--- the same without the template (Docker's own protection only)"
    fw remove >/dev/null
    if on stranger "nc -z -w 3 $edge_ip 25" </dev/null; then echo "INFO  $edge_ip:25 answers the routed stranger (no template)"
    else echo "INFO  $edge_ip:25 does not answer the routed stranger (no template)"; fi
    if on stranger "nc -z -w 3 $imap_ip 143" </dev/null; then echo "OPEN  $imap_ip:143 answers the stranger (routed, no template)"; else echo "CLOSED $imap_ip:143 for the stranger (routed, no template)"; fi
    for ip in $mta_ips; do
        if on stranger "nc -z -w 3 $ip 587"; then echo "OPEN  $ip:587 answers the stranger (routed, no template)"; else echo "CLOSED $ip:587 for the stranger (routed, no template)"; fi
    done
    routes del
    echo "--- positive control: does the route work? A throwaway container on a network in"
    echo "    Docker's routed mode (direct access to published ports allowed by design)"
    on_host "docker network create -o com.docker.network.bridge.gateway_mode_ipv4=routed --subnet 172.30.0.0/24 routedtest >/dev/null; docker run -d --name rt --network routedtest -p 8099:80 busybox:1.37 httpd -f -p 80 >/dev/null 2>&1; sleep 2" </dev/null
    on stranger "ip route replace 172.30.0.0/24 via $H" </dev/null
    if on stranger "nc -z -w 3 172.30.0.2 80" </dev/null; then echo "INFO  control 172.30.0.2:80 answers (no template): the route works"; else echo "INFO  control 172.30.0.2:80 does not answer: the route does not work"; fi
    fw apply >/dev/null
    if on stranger "nc -z -w 3 172.30.0.2 80" </dev/null; then echo "FAIL  control 172.30.0.2:80 answers with the template"; else echo "PASS  control 172.30.0.2:80 blocked by the template (catch-all drop)"; fi
    on stranger "ip route del 172.30.0.0/24" </dev/null
    on_host "docker rm -f rt >/dev/null; docker network rm routedtest >/dev/null" </dev/null
}

phase_ipv6() {
    echo "=== IPv6: the host's IPv6 address, the published ports"
    on_host "ip -6 addr show dev eth0 | grep inet6"
    for p in 25 8081 8080 143 587; do
        if on stranger "nc -6 -z -w 3 fd00:e505::10 $p"; then echo "FAIL  [fd00:e505::10]:$p answers"; else echo "PASS  [fd00:e505::10]:$p closed"; fi
    done
    echo "--- ip6tables nat rules for the published ports (none expected)"
    on_host "ip6tables -t nat -S 2>/dev/null | grep -E 'dport (25|8081|8080)' || echo 'none'"
    echo "--- listening sockets on IPv6"
    on_host "netstat -ltn | grep -E ':::(25|8081|8080) ' || echo 'none'"
}

phase_reboot() {
    echo "=== Reboot WITHOUT the boot unit: the rules are gone"
    rm -f "$RT/firewall-at-boot"
    lc restart host >/dev/null
    until on_host "docker info >/dev/null 2>&1"; do sleep 1; done
    appliance "up -d --wait" >/dev/null 2>&1
    on_host "iptables -n -L CT-DOCKER >/dev/null 2>&1 && echo 'rules present' || echo 'rules absent'"
    outside_test stranger | tail -n 4
    echo "=== Reboot WITH the boot unit (rules loaded before the engine starts)"
    touch "$RT/firewall-at-boot"
    lc restart host >/dev/null
    until on_host "docker info >/dev/null 2>&1"; do sleep 1; done
    on_host "cat /lab/boot-firewall.log"
    ssh_stand_in
    # The containers come back by themselves (restart unless-stopped).
    i=0; until [ "$(on_host "docker ps -q --filter health=healthy | wc -l")" -ge 5 ] || [ $i -ge 180 ]; do sleep 2; i=$((i + 2)); done
    on_host "docker ps --format '{{.Names}} {{.Status}}'"
    on_host "iptables -n -L DOCKER-USER --line-numbers"
    pattern --full
    rm -f "$RT/firewall-at-boot"
}

phase_outbound() {
    fw apply >/dev/null
    echo "=== Outbound with RESTRICT_OUTBOUND=yes: from inside each container (its own network namespace)"
    on_host "docker images -q busybox:1.37 | grep -q . || docker pull -q busybox:1.37 >/dev/null"
    for svc in mta webmail admin imap dkim; do
        for t in 203.0.113.40:25 203.0.113.40:53 203.0.113.40:80 203.0.113.40:443; do
            r=$(on_host "docker run --rm --network container:contingencia-$svc-1 busybox:1.37 sh -c 'nc -z -w 3 ${t%:*} ${t##*:} && echo open || echo blocked'" 2>&1 | tail -n 1)
            echo "$svc -> $t: $r"
        done
    done
    echo "--- the drops counted (CT-DROP)"
    on_host "iptables -n -v -L CT-DROP"
    echo "--- the kernel log of drops (limited)"
    on_host "dmesg 2>/dev/null | grep contingency-drop | tail -n 5 || echo 'kernel log not readable in the lab'"
}

phase_down() {
    lc down -v
    rm -rf "$RT"
}

[ $# -ge 1 ] || { sed -n '2,12p' "$0"; exit 2; }
[ "$1" = all ] && set -- up baseline trap template breaks internal ipv6 reboot outbound
for p in "$@"; do
    echo "##### $p"
    "phase_$p" 2>&1 | tee "$OUT/$p.txt"
done
