#!/bin/sh
# contingency-firewall.sh (ticket E5-05, docs/NETWORK.md): the host firewall
# rules of the appliance, for iptables (iptables-nft or iptables-legacy).
#
# Docker publishes a port by rewriting its destination (DNAT) before the
# host's INPUT rules are consulted: the packet is FORWARDED to the container
# and never reaches INPUT. A rule in INPUT (or a tool that writes only INPUT,
# such as ufw or firewalld zones by default) therefore does NOT protect a
# published port. Docker consults the chain DOCKER-USER, which it never
# flushes, before its own forwarding rules: the container rules are there.
# They match the ORIGINAL destination of the connection (the published
# address and port) through the connection tracker.
#
# Usage (as root):
#   contingency-firewall.sh [--conf FILE] apply        load the rules
#   contingency-firewall.sh [--conf FILE] trial [SEC]  load them, and remove
#                                    them after SEC seconds (default 120)
#                                    unless "confirm" is run before
#   contingency-firewall.sh [--conf FILE] confirm      keep the trial rules
#   contingency-firewall.sh [--conf FILE] remove       remove the rules
#   contingency-firewall.sh [--conf FILE] show         print the rules
#   contingency-firewall.sh [--conf FILE] print        print the commands that
#                                    apply would run, without running them
#
# Settings: /etc/contingency/firewall.conf (template: firewall.conf.example).
#
# SAFE PROCEDURE on a remote host: keep a second session open, run "trial",
# check from a NEW session (and from outside: test-from-outside.sh), then
# "confirm". If the new session cannot connect, wait: the rules are removed
# by themselves when the trial ends. Make them permanent with the systemd
# unit contingency-firewall.service (it loads them before Docker starts).
#
# Exit codes: 0 done, 1 refused (bad settings, not root, no iptables), 2 usage.

set -u
CONF=/etc/contingency/firewall.conf
IPT=${IPTABLES:-iptables}
MARK_DIR=${CONTINGENCY_FIREWALL_RUN:-/run/contingency-firewall}

usage() {
    sed -n '/^# Usage/,/^# Settings/p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

die() {
    echo "contingency-firewall: $*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --conf) [ $# -ge 2 ] || usage; CONF=$2; shift 2 ;;
        -h|--help) usage ;;
        *) break ;;
    esac
done
[ $# -ge 1 ] || usage
action=$1
shift

# A value from a KEY=VALUE file (the last one wins; surrounding quotes removed).
file_value() {
    sed -n "s/^[[:space:]]*$2=//p" "$1" | tail -n 1 | sed -e 's/[[:space:]]*$//' \
        -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/"
}

is_ipv4() {
    printf '%s\n' "$1" | grep -Eq '^([0-9]{1,3}\.){3}[0-9]{1,3}$'
}

is_ipv4_net() {
    printf '%s\n' "$1" | grep -Eq '^([0-9]{1,3}\.){3}[0-9]{1,3}(/[0-9]{1,2})?$'
}

load_settings() {
    [ -r "$CONF" ] || die "cannot read the settings file $CONF (template: firewall.conf.example)"
    for k in ENV_FILE EXT_IF MGMT_NET SSH_PORT HOST_INPUT EXTRA_INPUT RESTRICT_OUTBOUND \
             RESOLVERS MAIN_ADDR MAIN_PORT DROP_OTHER_FORWARD LOG_DROPS; do
        eval "$k=\$(file_value \"\$CONF\" $k)"
    done
    : "${SSH_PORT:=22}" "${HOST_INPUT:=yes}" "${RESTRICT_OUTBOUND:=no}" \
      "${DROP_OTHER_FORWARD:=yes}" "${LOG_DROPS:=yes}"
    { [ -n "$ENV_FILE" ] && [ -r "$ENV_FILE" ]; } || die "cannot read the appliance settings file ENV_FILE=$ENV_FILE"
    [ -n "$EXT_IF" ] || die "EXT_IF is empty (the external interface)"
    is_ipv4_net "$MGMT_NET" || die "MGMT_NET=\"$MGMT_NET\" is not an IPv4 address or range"
    SMTP_BIND=$(file_value "$ENV_FILE" CONTINGENCY_SMTP_BIND)
    WEB_BIND=$(file_value "$ENV_FILE" CONTINGENCY_WEBMAIL_BIND)
    ADMIN_BIND=$(file_value "$ENV_FILE" CONTINGENCY_ADMIN_BIND)
    : "${ADMIN_BIND:=127.0.0.1:8080}"
    TERMINATOR=$(file_value "$ENV_FILE" CONTINGENCY_TRUSTED_PROXY)
    for b in "$SMTP_BIND" "$WEB_BIND" "$ADMIN_BIND"; do
        is_ipv4 "${b%:*}" || die "\"$b\" in $ENV_FILE is not an IPv4 address:port (this version is IPv4 only)"
    done
    is_ipv4 "$TERMINATOR" || die "CONTINGENCY_TRUSTED_PROXY=\"$TERMINATOR\" is not an IPv4 address"
    case "$EXT_IF" in *[!A-Za-z0-9_.@+-]*) die "EXT_IF=\"$EXT_IF\" is not an interface name" ;; esac
}

# The match of a published address:port by the connection's original destination.
orig_match() {
    a=${1%:*}
    p=${1##*:}
    if [ "$a" = 0.0.0.0 ]; then
        echo "-p tcp -m conntrack --ctorigdstport $p --ctdir ORIGINAL"
    else
        echo "-p tcp -m conntrack --ctorigdst $a --ctorigdstport $p --ctdir ORIGINAL"
    fi
}

is_loopback() {
    case "${1%:*}" in 127.*) return 0 ;; esac
    return 1
}

# The rule list, one iptables argument list per line (printed, then run).
rules() {
    drop=DROP
    if [ "$LOG_DROPS" = yes ]; then
        drop=CT-DROP
        echo "-N CT-DROP"
        echo "-A CT-DROP -m limit --limit 5/min --limit-burst 10 -j LOG --log-prefix contingency-drop: --log-level 4"
        echo "-A CT-DROP -j DROP"
    fi

    # --- The containers (DOCKER-USER): inbound to the published ports, and
    # outbound from the containers.
    echo "-N CT-DOCKER"
    echo "-A CT-DOCKER -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN"
    echo "-A CT-DOCKER -m conntrack --ctstate INVALID -j $drop"
    # Mail: from anyone.
    echo "-A CT-DOCKER -i $EXT_IF $(orig_match "$SMTP_BIND") -j RETURN"
    # Webmail: from the web terminator only.
    echo "-A CT-DOCKER -i $EXT_IF -s $TERMINATOR $(orig_match "$WEB_BIND") -j RETURN"
    echo "-A CT-DOCKER -i $EXT_IF $(orig_match "$WEB_BIND") -j $drop"
    # Admin: from the management network only (on the loopback it is reached
    # through an SSH tunnel and never forwarded from outside).
    if ! is_loopback "$ADMIN_BIND"; then
        echo "-A CT-DOCKER -i $EXT_IF -s $MGMT_NET $(orig_match "$ADMIN_BIND") -j RETURN"
        echo "-A CT-DOCKER -i $EXT_IF $(orig_match "$ADMIN_BIND") -j $drop"
    fi
    # Anything else from outside towards a container: not a published port
    # (for example a route to a container address set by a neighbour).
    if [ "$DROP_OTHER_FORWARD" = yes ]; then
        echo "-A CT-DOCKER -i $EXT_IF -j $drop"
    fi
    # The webmail and admin networks (bridges ct-web, ct-admin: named in
    # compose.release.yaml) never open connections to the outside.
    echo "-A CT-DOCKER -i ct-web -o $EXT_IF -j $drop"
    echo "-A CT-DOCKER -i ct-admin -o $EXT_IF -j $drop"
    # The mta (bridge ct-edge): mail and name resolution only.
    if [ "$RESTRICT_OUTBOUND" = yes ]; then
        echo "-A CT-DOCKER -i ct-edge -o $EXT_IF -p tcp --dport 25 -j RETURN"
        if [ -n "$MAIN_ADDR" ] && [ -n "$MAIN_PORT" ]; then
            echo "-A CT-DOCKER -i ct-edge -o $EXT_IF -d $MAIN_ADDR -p tcp --dport $MAIN_PORT -j RETURN"
        fi
        for r in $RESOLVERS; do
            echo "-A CT-DOCKER -i ct-edge -o $EXT_IF -d $r -p udp --dport 53 -j RETURN"
            echo "-A CT-DOCKER -i ct-edge -o $EXT_IF -d $r -p tcp --dport 53 -j RETURN"
        done
        echo "-A CT-DOCKER -o $EXT_IF -j $drop"
    fi
    echo "-A CT-DOCKER -j RETURN"

    # --- The host itself (INPUT).
    if [ "$HOST_INPUT" = yes ]; then
        echo "-N CT-INPUT"
        echo "-A CT-INPUT -i lo -j ACCEPT"
        echo "-A CT-INPUT -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT"
        echo "-A CT-INPUT -m conntrack --ctstate INVALID -j DROP"
        echo "-A CT-INPUT -p icmp --icmp-type echo-request -m limit --limit 10/s -j ACCEPT"
        echo "-A CT-INPUT -s $MGMT_NET -p tcp --dport $SSH_PORT -j ACCEPT"
        # Name resolution from the mta, when the host itself is the resolver.
        # Nothing else from the containers reaches the host.
        echo "-A CT-INPUT -i ct-edge -p udp --dport 53 -j ACCEPT"
        echo "-A CT-INPUT -i ct-edge -p tcp --dport 53 -j ACCEPT"
        for e in $EXTRA_INPUT; do
            proto=${e%%:*}; rest=${e#*:}; port=${rest%%:*}; src=${rest#*:}
            echo "-A CT-INPUT -s $src -p $proto --dport $port -j ACCEPT"
        done
        echo "-A CT-INPUT -j $drop"
    fi
}

need_root() {
    [ "$(id -u)" = 0 ] || die "run as root"
    command -v "$IPT" >/dev/null 2>&1 || die "$IPT is not installed"
}

# Removes our jumps and chains (idempotent); leaves DOCKER-USER to Docker.
remove_rules() {
    while $IPT -D DOCKER-USER -j CT-DOCKER 2>/dev/null; do :; done
    while $IPT -D INPUT -j CT-INPUT 2>/dev/null; do :; done
    for c in CT-DOCKER CT-INPUT CT-DROP; do
        $IPT -F "$c" 2>/dev/null && $IPT -X "$c" 2>/dev/null
    done
    return 0
}

apply_rules() {
    tmp=$(mktemp) || die "cannot create a temporary file"
    rules > "$tmp"
    remove_rules
    # DOCKER-USER may not exist yet (the rules load before Docker starts):
    # Docker keeps an existing DOCKER-USER chain and its rules.
    if ! $IPT -n -L DOCKER-USER >/dev/null 2>&1; then
        $IPT -N DOCKER-USER || die "cannot create DOCKER-USER"
        $IPT -A DOCKER-USER -j RETURN
        $IPT -C FORWARD -j DOCKER-USER 2>/dev/null || $IPT -I FORWARD 1 -j DOCKER-USER
    fi
    n=0
    failed=
    while IFS= read -r line; do
        n=$((n + 1))
        # shellcheck disable=SC2086 # one rule: its words are the arguments
        if ! $IPT $line; then
            failed="rule $n refused: $line"
            break
        fi
    done < "$tmp"
    rm -f "$tmp"
    if [ -n "$failed" ]; then
        remove_rules
        die "$failed (nothing is left loaded)"
    fi
    $IPT -I DOCKER-USER 1 -j CT-DOCKER || { remove_rules; die "cannot insert the DOCKER-USER jump"; }
    if [ "$HOST_INPUT" = yes ]; then
        $IPT -I INPUT 1 -j CT-INPUT || { remove_rules; die "cannot insert the INPUT jump"; }
    fi
    echo "contingency-firewall: $n rules loaded"
}

case "$action" in
    print)
        load_settings
        rules | sed "s/^/$IPT /"
        ;;
    apply)
        need_root; load_settings
        apply_rules
        ;;
    trial)
        sec=${1:-120}
        case "$sec" in ''|*[!0-9]*) usage ;; esac
        need_root; load_settings
        mkdir -p "$MARK_DIR" && rm -f "$MARK_DIR/confirmed"
        apply_rules
        # Detached: the removal happens even if this session is cut.
        nohup sh -c "sleep $sec; [ -e '$MARK_DIR/confirmed' ] || IPTABLES='$IPT' sh '$0' --conf '$CONF' remove" \
            >/dev/null 2>&1 &
        echo "contingency-firewall: trial for $sec seconds; check from a NEW session, then run: $0 confirm"
        ;;
    confirm)
        mkdir -p "$MARK_DIR" && touch "$MARK_DIR/confirmed"
        echo "contingency-firewall: the rules stay loaded (enable contingency-firewall.service to load them at boot)"
        ;;
    remove)
        need_root
        remove_rules
        echo "contingency-firewall: rules removed"
        ;;
    show)
        need_root
        for c in DOCKER-USER CT-DOCKER INPUT CT-INPUT CT-DROP; do
            $IPT -n -v --line-numbers -L "$c" 2>/dev/null
            echo
        done
        ;;
    *) usage ;;
esac
