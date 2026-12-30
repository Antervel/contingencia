#!/bin/sh
# shellcheck disable=SC2016
# preflight.sh (Epic 5, tickets E5-01, E5-08): the readiness check of a host,
# run BEFORE installing. Read-only: it changes nothing on the host, starts
# nothing, writes nothing. Each check prints one line:
#
#   PASS     ready
#   WARN     works, but read the advice (-> line)
#   FAIL     must be fixed before installing (-> line says how)
#   UNKNOWN  the check could not run (a missing tool, a timeout): counted as a
#            warning, never as a pass
#   INFO     for the record
#
#   sh install/preflight.sh [options]          (from the installation folder)
#
#   --env FILE            settings file (default ./.env)
#   --main HOST[:PORT]    main's address: is it reachable on port 25 from here?
#   --outbound-host HOST  a mail server on the internet, to see whether the
#                         provider blocks outgoing port 25 (default:
#                         gmail-smtp-in.l.google.com)
#   --no-outside          skip the checks that go outside the host (public
#                         DNS, reverse DNS, outgoing port 25, the registry)
#   --disk-gb N           the disk planned for the volumes (docs/SIZING.md):
#                         warn if Docker's storage has less free
#   --bundle BUNDLE       the offline bundle (E5-09: the bundle file or the
#                         folder it was unpacked into) instead of the registry
#   --upgrade             the host runs an earlier release, and this kit is the
#                         new one (upgrade.sh): check that the upgrade from the
#                         installed release (CONTINGENCY_TAG) is supported
#   --only-config         check the settings file only (E5-01)
#
# Run it as the user that will install (root, or a user in the docker group
# who can read the certificate and its key).
#
# Exit code: 0 ready (warnings may be printed), 1 at least one FAIL, 2 wrong
# usage.
#
# Test hook (install/tests only): PREFLIGHT_OS_RELEASE names the os-release
# file to read instead of /etc/os-release.
set -u

here=$(cd "$(dirname "$0")" && pwd)
env_file=./.env
main=""
outbound=gmail-smtp-in.l.google.com
outside=1
disk_gb=""
bundle=""
only_config=0
upgrade=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?--env needs a file}; shift 2 ;;
        --main) main=${2:?}; shift 2 ;;
        --outbound-host) outbound=${2:?}; shift 2 ;;
        --no-outside) outside=0; shift ;;
        --disk-gb) disk_gb=${2:?}; shift 2 ;;
        --bundle) bundle=${2:?}; shift 2 ;;
        --only-config) only_config=1; shift ;;
        --upgrade) upgrade=1; shift ;;
        -h|--help) sed -n '3,40p' "$0"; exit 0 ;;
        *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
    esac
done
case "$disk_gb" in *[!0-9]*) echo "--disk-gb takes a whole number" >&2; exit 2 ;; esac

# shellcheck source=install/lib/common.sh
. "$here/lib/common.sh"
# shellcheck source=install/lib/validate.sh
. "$here/lib/validate.sh"
kit_init "$env_file"
# Before an installation, install.sh puts the certificate into the TLS folder.
if ! v_installed; then VALIDATE_TLS_DIR_LATER=1; fi
have() { command -v "$1" >/dev/null 2>&1; }
# A command cut off after N seconds (UNKNOWN rather than a hang).
limit() { n=$1; shift; if have timeout; then timeout "$n" "$@"; else "$@"; fi; }

# ---- settings (E5-01) --------------------------------------------------------
settings() {
    echo "== Settings ($env_file)"
    out=$(validate_env_file "$env_file"; echo "#counts $VALIDATE_ERRORS $VALIDATE_WARNINGS")
    printf '%s\n' "$out" | grep -v '^#counts' | while IFS= read -r l; do
        case "$l" in
            "ERROR   "*) printf 'FAIL    settings: %s\n' "${l#ERROR   }" ;;
            "WARNING "*) printf 'WARN    settings: %s\n' "${l#WARNING }" ;;
            *) printf '%s\n' "$l" ;;
        esac
    done
    # shellcheck disable=SC2046 # two numbers
    set -- $(printf '%s\n' "$out" | sed -n 's/^#counts //p')
    KIT_FAIL=$((KIT_FAIL + $1)); KIT_WARN=$((KIT_WARN + $2))
    [ "$1" = 0 ] && say PASS "settings: the file passes the validation ($2 warning(s))"
}

if [ "$only_config" = 1 ]; then
    settings
    echo "$KIT_FAIL failure(s), $KIT_WARN warning(s)"
    [ "$KIT_FAIL" = 0 ] || { echo "NOT READY: fix the failures above, then run this check again."; exit 1; }
    echo "The settings are ready."
    exit 0
fi

# ---- 1. host -----------------------------------------------------------------
echo "== Host"
osr=${PREFLIGHT_OS_RELEASE:-/etc/os-release}
if [ -r "$osr" ]; then
    id=$(sed -n 's/^ID=//p' "$osr" | tr -d '"'); ver=$(sed -n 's/^VERSION_ID=//p' "$osr" | tr -d '"')
    case "$id $ver" in
        "ubuntu 24.04"|"debian 12") say PASS "operating system: $id $ver (supported)" ;;
        *) say WARN "operating system: $id $ver is not a supported system" "supported: Ubuntu 24.04, Debian 12 (docs/SIZING.md); other systems are untested" ;;
    esac
else
    say UNKNOWN "operating system: $osr cannot be read"
fi
arch=$(uname -m)
case "$arch" in
    x86_64|amd64) say PASS "architecture: $arch" ;;
    *) say FAIL "architecture: $arch" "the release images are built for x86-64 only" ;;
esac
if ! have_program docker; then
    say FAIL "container runtime: the docker command is not installed" "install Docker Engine 26 or later (docs/SIZING.md)"
    docker_ok=0
elif ! sv=$(docker version -f '{{.Server.Version}}' 2>/dev/null); then
    say FAIL "container runtime: the daemon does not answer this user" "start Docker, or add this user to the docker group (then log in again)"
    docker_ok=0
else
    docker_ok=1
    if version_ge "$sv" 26.0; then say PASS "container runtime: Docker Engine $sv"
    else say FAIL "container runtime: Docker Engine $sv is older than 26.0" "upgrade Docker Engine"; fi
    cv=$(docker compose version --short 2>/dev/null || true)
    if [ -z "$cv" ]; then say FAIL "Compose: the docker compose plugin is not installed" "install docker-compose-plugin (v2.24 or later)"
    elif version_ge "$cv" 2.24; then say PASS "Compose: v${cv#v}"
    else say FAIL "Compose: v${cv#v} is older than v2.24" "upgrade docker-compose-plugin"; fi
fi
if [ "$docker_ok" = 1 ]; then
    root=$(docker info -f '{{.DockerRootDir}}' 2>/dev/null)
    free_kb=$(df -Pk "$root" 2>/dev/null | awk 'NR == 2 { print $4 }')
    if [ -z "$free_kb" ]; then
        say UNKNOWN "disk: the free space of Docker's storage ($root) cannot be read"
    else
        gb=$((free_kb / 1048576))
        need=${disk_gb:-0}
        if [ "$gb" -lt 10 ]; then say FAIL "disk: $gb GB free in Docker's storage ($root)" "at least 10 GB for the images, plus the volumes (docs/SIZING.md section 4)"
        elif [ "$gb" -lt $((need + 10)) ]; then say WARN "disk: $gb GB free in Docker's storage, less than the $need GB planned plus 10 GB" "see docs/SIZING.md section 4"
        elif [ "$gb" -lt 20 ]; then say WARN "disk: $gb GB free in Docker's storage ($root)" "20 GB or more recommended, plus the volumes (docs/SIZING.md)"
        else say PASS "disk: $gb GB free in Docker's storage ($root)"; fi
    fi
fi
mem_kb=$(awk '/^MemTotal:/ { print $2 }' /proc/meminfo 2>/dev/null)
if [ -z "$mem_kb" ]; then say UNKNOWN "memory: /proc/meminfo cannot be read"
elif [ "$mem_kb" -lt 1800000 ]; then say FAIL "memory: $((mem_kb / 1024)) MB" "at least 2 GB (docs/SIZING.md)"
elif [ "$mem_kb" -lt 3800000 ]; then say WARN "memory: $((mem_kb / 1024)) MB (the minimum)" "4 GB recommended (docs/SIZING.md)"
else say PASS "memory: $((mem_kb / 1024)) MB"; fi
cpus=$(nproc 2>/dev/null || echo 0)
if [ "$cpus" -ge 2 ]; then say PASS "processors: $cpus"; else say WARN "processors: $cpus" "2 or more (docs/SIZING.md)"; fi
if have timedatectl; then
    case "$(timedatectl show -p NTPSynchronized --value 2>/dev/null)" in
        yes) say PASS "clock: synchronized" ;;
        no) say FAIL "clock: not synchronized" "enable it: sudo timedatectl set-ntp true (DKIM signatures and certificates depend on it: docs/SIZING.md section 5)" ;;
        *) say UNKNOWN "clock: timedatectl did not answer" ;;
    esac
elif have chronyc; then
    if chronyc -n tracking 2>/dev/null | grep -q 'Leap status *: Normal'; then say PASS "clock: synchronized (chrony)"
    else say FAIL "clock: chrony is not synchronized" "check chronyc sources (docs/SIZING.md section 5)"; fi
else
    say UNKNOWN "clock: neither timedatectl nor chronyc is installed: synchronization not checked" "install systemd-timesyncd or chrony"
fi
fw=""
for s in contingency-firewall nftables ufw firewalld; do
    if have systemctl && systemctl is-active -q "$s" 2>/dev/null; then fw="$fw $s"; fi
done
say INFO "host firewall: active services:${fw:- none found} (the template: install/firewall/)"

# ---- 2. container runtime ----------------------------------------------------
if [ "$docker_ok" = 1 ]; then
    echo "== Container runtime"
    sock=/var/run/docker.sock
    if [ -S "$sock" ]; then
        gid=$(stat -c %g "$sock" 2>/dev/null)
        want=$(env_value DOCKER_GID)
        if [ -n "$want" ] && [ "$want" != "$gid" ]; then
            say FAIL "socket: $sock belongs to group $gid, the settings say DOCKER_GID=$want" "set DOCKER_GID=$gid in $env_file"
        else
            say PASS "socket: $sock, group $gid (DOCKER_GID=$gid)"
        fi
    else
        say UNKNOWN "socket: $sock does not exist (a different socket path is not supported by the release definition)"
    fi
    ld=$(docker info -f '{{.LoggingDriver}}' 2>/dev/null)
    if [ "$ld" = json-file ] && ! grep -q '"max-size"' /etc/docker/daemon.json 2>/dev/null; then
        say WARN "daemon logs: json-file without a size limit (the appliance caps its own logs)" "set log-opts max-size in /etc/docker/daemon.json for the other containers (docs/SIZING.md section 5)"
    else
        say PASS "daemon logs: $ld"
    fi
    say INFO "live restore: $(docker info -f '{{.LiveRestoreEnabled}}' 2>/dev/null) (false is Docker's default and the tested choice: docs/SIZING.md section 6)"
fi

# ---- 3. network --------------------------------------------------------------
echo "== Network"
smtp=$(env_value CONTINGENCY_SMTP_BIND); smtp_addr=${smtp%:*}
host=$(env_value CONTINGENCY_PUBLIC_HOSTNAME)
for name in CONTINGENCY_SMTP_BIND CONTINGENCY_WEBMAIL_BIND CONTINGENCY_ADMIN_BIND; do
    b=$(env_value "$name"); [ -n "$b" ] || continue
    a=${b%:*}
    case "$a" in 0.0.0.0|127.0.0.1) continue ;; esac
    if have ip; then
        if ip -o -4 addr show 2>/dev/null | grep -q " $a/"; then say PASS "$name: $a is an address of this host"
        else say FAIL "$name: $a is not an address of this host" "use an address shown by: ip -4 addr"; fi
    else
        say UNKNOWN "$name: the ip command is missing: the address was not checked"
    fi
done
case "$smtp_addr" in
    10.*|192.168.*|172.1[6-9].*|172.2[0-9].*|172.3[01].*|127.*) private=1 ;;
    *) private=0 ;;
esac
if [ "$outside" = 0 ]; then
    say INFO "public DNS, reverse DNS, outgoing port 25: not checked (--no-outside)"
elif [ -n "$host" ]; then
    addrs=$(getent ahostsv4 "$host" 2>/dev/null | awk '{ print $1 }' | sort -u | tr '\n' ' ')
    if [ -z "$addrs" ]; then
        say WARN "DNS: $host does not resolve" "publish its A record (a human task: the DNS checklist, E5-10); mail cannot arrive until it does"
    elif [ "$private" = 1 ]; then
        say INFO "DNS: $host resolves to $addrs; port 25 is bound to a private address ($smtp_addr): the router or firewall must forward port 25 to it"
    elif printf ' %s' "$addrs" | grep -q " $smtp_addr "; then
        say PASS "DNS: $host resolves to $smtp_addr"
    else
        say WARN "DNS: $host resolves to $addrs, not to $smtp_addr (CONTINGENCY_SMTP_BIND)" "correct the A record, or the bind address"
    fi
    for a in $addrs; do
        r=$(getent hosts "$a" 2>/dev/null | awk '{ print $2 }')
        if [ "$r" = "$host" ]; then say PASS "reverse DNS: $a is $host"
        else say WARN "reverse DNS: $a is ${r:-not named}, not $host" "ask the provider to set the reverse name of $a to $host: receivers distrust mail from an address whose name does not match"; fi
    done
    out=$(limit 10 openssl s_client -starttls smtp -connect "$outbound:25" </dev/null 2>&1)
    case "$out" in
        *CONNECTED*) say PASS "outgoing port 25: $outbound answers" ;;
        *) if have openssl; then say WARN "outgoing port 25: $outbound does not answer within 10 s" "many providers block outgoing port 25; ask the provider to open it (the appliance sends to main and, for non-relayed domains, to the internet)"
           else say UNKNOWN "outgoing port 25: openssl is missing"; fi ;;
    esac
fi
if [ -n "$main" ]; then
    case "$main" in *:*) mt=$main ;; *) mt=$main:25 ;; esac
    out=$(limit 10 openssl s_client -starttls smtp -connect "$mt" </dev/null 2>&1)
    case "$out" in
        *CONNECTED*) say PASS "main: $mt accepts a connection from this host" ;;
        *) say WARN "main: $mt does not answer from this host within 10 s" "main must accept the appliance's address (a human task: the checklist for main, E5-10); mail waits in the queue until it does" ;;
    esac
else
    say INFO "main: not checked (give --main HOST to test that it accepts this host)"
fi

# ---- 4. settings, certificate ------------------------------------------------
settings

# ---- the release of this kit (E5-09) ------------------------------------------
release=$(kit_release)
if [ -n "$release" ]; then
    echo "== Release (this kit: $release)"
    min=$(sed -n 's/^upgrade_from_min=//p' "$KIT_DIR/release-manifest.txt" | head -n 1)
    if [ "$upgrade" = 0 ] && [ "$TAG" = "$release" ]; then
        say PASS "release: CONTINGENCY_TAG=$TAG is this kit's release"
    elif [ "$upgrade" = 0 ]; then
        say FAIL "release: CONTINGENCY_TAG=$TAG, but this kit is release $release" "a new installation: set CONTINGENCY_TAG=$release; an installed appliance: use install/upgrade.sh of this kit"
    elif [ "$TAG" = "$release" ]; then
        say FAIL "release: the appliance is already at release $release" "nothing to upgrade"
    elif version_ge "$TAG" "$release"; then
        say FAIL "release: the installed release $TAG is newer than this kit's $release" "a downgrade is a rollback (docs/UPGRADE.md), not an upgrade"
    elif [ -n "$min" ] && ! version_ge "$TAG" "$min"; then
        say FAIL "release: release $release can be installed over $min or later; this appliance runs $TAG" "upgrade to release $min first (its release notes), then to $release"
    else
        say PASS "release: the upgrade from $TAG to $release is supported (from ${min:-any} on)"
    fi
fi
cert=$(env_value CONTINGENCY_TLS_CERT)
if [ -r "$cert" ] && have openssl; then
    echo "== Certificate ($cert)"
    # (Expiry, host name and key: the settings check above.)
    n=$(grep -c 'BEGIN CERTIFICATE' "$cert")
    subj=$(openssl x509 -noout -subject -nameopt RFC2253 -in "$cert" 2>/dev/null | sed 's/^subject=//')
    iss=$(openssl x509 -noout -issuer -nameopt RFC2253 -in "$cert" 2>/dev/null | sed 's/^issuer=//')
    if [ "$n" -ge 2 ]; then say PASS "certificate: full chain ($n certificates)"
    elif [ "$subj" = "$iss" ]; then say WARN "certificate: self-signed" "senders that verify will refuse it; use a certificate from a public authority"
    else say FAIL "certificate: the file holds the certificate only, without its chain" "use the full-chain file (fullchain.pem)"; fi
fi

# ---- 5. images ---------------------------------------------------------------
if [ "$docker_ok" = 1 ] && [ -n "$TAG" ]; then
    echo "== Images (release $TAG)"
    if [ -n "$bundle" ] && { [ -f "$bundle" ] || [ -r "$bundle/images/BUNDLE.txt" ]; }; then
        if out=$(sh "$here/bundle/load-bundle.sh" --check "$bundle" 2>&1); then
            say PASS "bundle: $(printf '%s\n' "$out" | grep '^release ' | head -n 1); every file matches its checksum"
        else
            say FAIL "bundle: $(printf '%s\n' "$out" | grep REFUSED | head -n 1)" "copy the bundle again"
        fi
    elif [ -n "$bundle" ]; then
        if [ ! -r "$bundle/SHA256SUMS" ]; then
            say FAIL "bundle: $bundle/SHA256SUMS is missing" "copy the whole offline bundle (E5-09)"
        elif (cd "$bundle" && sha256sum -c --quiet SHA256SUMS >/dev/null 2>&1); then
            say PASS "bundle: every file in $bundle matches its checksum"
        else
            say FAIL "bundle: a file in $bundle does not match its checksum" "copy the bundle again"
        fi
    else
        for ref in $(kit_images); do
            if docker image inspect "$ref" >/dev/null 2>&1; then
                say PASS "image: $ref is present"
            elif [ "$outside" = 0 ]; then
                say WARN "image: $ref is not present, and the registry was not checked (--no-outside)" "use the offline bundle (--bundle)"
            else
                out=$(limit 30 docker manifest inspect "$ref" 2>&1); rc=$?
                case "$rc:$out" in
                    0:*) say PASS "image: $ref exists in the registry" ;;
                    *"no such manifest"*|*"not found"*|*manifest\ unknown*) say FAIL "image: $ref does not exist in the registry" "check CONTINGENCY_TAG" ;;
                    *) say UNKNOWN "image: the registry did not answer for $ref" "check the network, or use the offline bundle (--bundle)" ;;
                esac
            fi
        done
    fi
fi

# ---- 6. an existing installation ---------------------------------------------
if [ "$docker_ok" = 1 ] && [ -n "$PROJECT" ]; then
    echo "== Existing installation"
    vols=$(docker volume ls -q --filter "name=^${PROJECT}_" 2>/dev/null | tr '\n' ' ')
    ctrs=$(docker ps -aq --filter "label=com.docker.compose.project=$PROJECT" 2>/dev/null | wc -l | tr -d ' ')
    other=$(v_running_value COMPOSE_PROJECT_NAME)
    if [ -n "$other" ] && [ "$other" != "$PROJECT" ]; then
        say FAIL "an appliance with the project name \"$other\" exists on this host" "one appliance per host; use its settings file, or remove it first (a migration)"
    elif [ -n "$vols" ] || [ "$ctrs" -gt 0 ]; then
        say INFO "an installation of \"$PROJECT\" exists (volumes: ${vols:-none}; containers: $ctrs): install.sh will keep its data and continue or verify it"
    else
        say PASS "no installation of \"$PROJECT\" on this host"
    fi
fi

echo "== Result: $KIT_PASS passed, $KIT_WARN warning(s), $KIT_FAIL failure(s)"
if [ "$KIT_FAIL" -gt 0 ]; then
    echo "NOT READY: fix every FAIL above, then run this check again."
    exit 1
fi
if [ "$KIT_WARN" -gt 0 ]; then echo "READY (read the warnings above)"; else echo "READY"; fi
