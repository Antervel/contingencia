#!/bin/sh
# test-from-outside.sh (ticket E5-05, docs/NETWORK.md): run on a machine
# OUTSIDE the appliance host (never on the host itself: a connection from the
# host to its own address takes another path). Checks which TCP ports of the
# appliance answer from this machine, and prints PASS or FAIL per port.
#
#   test-from-outside.sh [options] ADDRESS
#     --smtp PORT      the published mail port (default 25)
#     --web PORT       the published webmail port (CONTINGENCY_WEBMAIL_BIND)
#     --admin PORT     the published admin port (omit when it is on the loopback)
#     --allowed LIST   which of "web", "admin" THIS machine may reach,
#                      comma separated (the terminator: web; the management
#                      network: admin; anyone else: none). Default: none.
#     --ssh PORT       the host's remote login port, expected open only with
#                      --allowed ssh (default 22)
#     --full           also scan all 65535 TCP ports (needs nmap): any open
#                      port that is not expected fails
#     --udp            also scan the 50 most common UDP ports (needs nmap and
#                      root): any port that answers fails
#
# Expected: mail open; webmail, admin and SSH open only when allowed; every
# internal port of the appliance closed (IMAP, LMTP, authentication,
# submission, the signer, the Docker API).
#
# Exit codes: 0 all PASS, 1 a FAIL, 2 usage or a missing tool.

set -u
smtp=25 web='' admin='' ssh=22 allowed='' full=0 udp=0
usage() {
    sed -n '/^#   test-from-outside/,/^# Expected/p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}
while [ $# -gt 0 ]; do
    case "$1" in
        --smtp) smtp=$2; shift 2 ;;
        --web) web=$2; shift 2 ;;
        --admin) admin=$2; shift 2 ;;
        --ssh) ssh=$2; shift 2 ;;
        --allowed) allowed=$2; shift 2 ;;
        --full) full=1; shift ;;
        --udp) udp=1; shift ;;
        -h|--help) usage ;;
        -*) usage ;;
        *) break ;;
    esac
done
[ $# -eq 1 ] || usage
addr=$1

if command -v nc >/dev/null 2>&1; then
    probe() { nc -z -w 3 "$addr" "$1" >/dev/null 2>&1; }
elif command -v nmap >/dev/null 2>&1; then
    probe() { nmap -Pn -sT -p "$1" "$addr" 2>/dev/null | grep -q "^$1/tcp *open "; }
else
    echo "test-from-outside: needs nc or nmap" >&2
    exit 2
fi

fails=0
passes=0
is_allowed() {
    case ",$allowed," in *",$1,"*) return 0 ;; esac
    return 1
}

# check PORT EXPECTATION(open|closed) DESCRIPTION
check() {
    if probe "$1"; then got=open; else got=closed; fi
    if [ "$got" = "$2" ]; then
        echo "PASS  $1/tcp $3: $got"
        passes=$((passes + 1))
    else
        echo "FAIL  $1/tcp $3: $got, expected $2"
        fails=$((fails + 1))
    fi
}

expected_open="$smtp"
echo "--- $addr, from this machine (allowed: ${allowed:-none})"
check "$smtp" open "mail (mta)"
if [ -n "$web" ]; then
    if is_allowed web; then check "$web" open "webmail"; expected_open="$expected_open $web"
    else check "$web" closed "webmail (only the terminator)"; fi
fi
if [ -n "$admin" ]; then
    if is_allowed admin; then check "$admin" open "admin"; expected_open="$expected_open $admin"
    else check "$admin" closed "admin (only the management network)"; fi
fi
if is_allowed ssh; then check "$ssh" open "host remote login"; expected_open="$expected_open $ssh"
else check "$ssh" closed "host remote login (only the management network)"; fi

# The internal ports of the appliance, and the usual defaults of what must
# never be published (each skipped when it is one of the published ports).
for entry in 24:"LMTP (imap)" 143:"IMAP (imap)" 993:"IMAPS" 110:"POP3" 995:"POP3S" \
             4190:"ManageSieve" 12345:"authentication (imap)" 587:"submission (mta)" \
             465:"submissions" 8892:"milter (dkim)" 2375:"Docker API" 2376:"Docker API (TLS)" \
             80:"HTTP (webmail container port)" 8080:"admin container port" \
             8025:"test sink API" 3306:"database" 5432:"database"; do
    port=${entry%%:*}
    case " $expected_open $web $admin " in *" $port "*) continue ;; esac
    check "$port" closed "${entry#*:}"
done

if [ "$full" = 1 ]; then
    command -v nmap >/dev/null 2>&1 || { echo "test-from-outside: --full needs nmap" >&2; exit 2; }
    echo "--- all TCP ports (nmap -p- -sT)"
    open=$(nmap -Pn -sT -p- -T4 --open -oG - "$addr" 2>/dev/null \
        | sed -n 's/.*Ports: //p' | tr ',' '\n' | sed -n 's|^ *\([0-9]*\)/open/.*|\1|p')
    extra=0
    for p in $open; do
        case " $expected_open " in
            *" $p "*) ;;
            *) echo "FAIL  $p/tcp open, not expected"; extra=$((extra + 1)) ;;
        esac
    done
    if [ "$extra" -eq 0 ]; then
        echo "PASS  all TCP ports: open only $(printf '%s\n' "$open" | paste -sd, -)"
        passes=$((passes + 1))
    else
        fails=$((fails + extra))
    fi
fi

if [ "$udp" = 1 ]; then
    command -v nmap >/dev/null 2>&1 || { echo "test-from-outside: --udp needs nmap" >&2; exit 2; }
    echo "--- the 50 most common UDP ports (nmap -sU)"
    # "open|filtered" is what a dropped UDP port looks like; only "open" fails.
    open=$(nmap -Pn -sU --top-ports 50 -oG - "$addr" 2>/dev/null \
        | sed -n 's/.*Ports: //p' | tr ',' '\n' | sed -n 's|^ *\([0-9]*\)/open/udp.*|\1|p')
    if [ -z "$open" ]; then
        echo "PASS  UDP: no port answers"
        passes=$((passes + 1))
    else
        for p in $open; do echo "FAIL  $p/udp answers"; fails=$((fails + 1)); done
    fi
fi

echo "--- $passes PASS, $fails FAIL"
[ "$fails" -eq 0 ]
