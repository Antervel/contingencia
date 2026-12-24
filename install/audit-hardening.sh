#!/bin/sh
# shellcheck disable=SC2015,SC2016
# (SC2015: pass and fail always succeed, so "a && pass || fail" is safe;
#  SC2016: the single-quoted strings are Go templates for docker inspect.)
# audit-hardening.sh (ticket E5-03): check the RUNNING appliance against the
# hardening rules of docs/HARDENING.md, through the container runtime's
# inspection output only. Read-only: it changes nothing and prints no secret
# (no environment value, no file content).
#
#   sh install/audit-hardening.sh [--project NAME] [--env FILE]
#
#   --project NAME  the Compose project (default: COMPOSE_PROJECT_NAME from
#                   --env, else from ./.env, else "contingency")
#   --env FILE      the settings file; when given, the published addresses
#                   are compared with it
#
# Prints PASS or FAIL per rule and container; exits with the number of
# failures (0: all rules hold). AUDIT_ALLOW_EXTRA lists extra containers that
# may exist in the project (the test overlay's services, in the pipeline).
#
# The expected values below ARE the rules of docs/HARDENING.md: change both
# together. A documented exception (a container that starts as root) is
# checked as an exception, so removing or widening it is also reported.

set -u

PROJECT=""
ENV_FILE=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --project) PROJECT="$2"; shift 2 ;;
        --env) ENV_FILE="$2"; shift 2 ;;
        -h|--help) sed -n '5,23p' "$0"; exit 0 ;;
        *) echo "audit-hardening: unknown argument $1" >&2; exit 64 ;;
    esac
done

# A value from the settings file, without sourcing it.
env_value() {
    [ -n "$ENV_FILE" ] && [ -f "$ENV_FILE" ] || return 0
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ENV_FILE" | tail -n 1 | sed 's/^"\(.*\)"$/\1/; s/^'"'"'\(.*\)'"'"'$/\1/'
}

if [ -z "$PROJECT" ]; then
    PROJECT=$(env_value COMPOSE_PROJECT_NAME)
fi
if [ -z "$PROJECT" ] && [ -f .env ]; then
    PROJECT=$(sed -n 's/^COMPOSE_PROJECT_NAME=//p' .env | tail -n 1)
fi
PROJECT=${PROJECT:-contingency}
PROJECT_NET_PREFIX="${PROJECT}_"

SERVICES="admin imap dkim mta webmail"
FAILS=0
CHECKS=0
pass() { CHECKS=$((CHECKS + 1)); echo "PASS $1"; }
fail() { CHECKS=$((CHECKS + 1)); FAILS=$((FAILS + 1)); echo "FAIL $1"; }

# ---- the rules (docs/HARDENING.md, section 2) --------------------------------

caps_of() {
    case "$1" in
        admin) echo "" ;;
        imap) echo "CHOWN DAC_OVERRIDE SETGID SETUID SYS_CHROOT" ;;
        dkim) echo "CHOWN DAC_READ_SEARCH SETGID SETUID" ;;
        mta) echo "CHOWN DAC_OVERRIDE FOWNER SETGID SETUID SYS_CHROOT" ;;
        webmail) echo "CHOWN SETGID SETUID" ;;
    esac
}

tmpfs_of() {
    case "$1" in
        admin) echo "/tmp" ;;
        imap) echo "/run/dovecot /tmp /var/lib/dovecot" ;;
        dkim) echo "/run /tmp /var/spool/rsyslog" ;;
        mta) echo "/etc/postfix /tmp /var/lib/postfix" ;;
        webmail) echo "/run /tmp" ;;
    esac
}

# The user the container starts as ("" = root: the documented exception for
# the services whose master process starts as root and drops privileges).
user_of() {
    case "$1" in
        admin) echo "9999:9999" ;;
        *) echo "" ;;
    esac
}

pids_of() {
    case "$1" in
        admin|dkim) echo 128 ;;
        imap|mta) echo 512 ;;
        webmail) echo 256 ;;
    esac
}

# Mounts: destination|type|rw (exact list, sorted).
mounts_of() {
    case "$1" in
        admin) printf '%s\n' \
            "/data/config|volume|true" \
            "/data/dkim-keys|volume|true" \
            "/run/secrets/contingency|bind|false" \
            "/var/run/docker.sock|bind|true" ;;
        imap) printf '%s\n' \
            "/config|volume|false" \
            "/var/mail/vhosts|volume|true" ;;
        dkim) printf '%s\n' \
            "/config|volume|false" \
            "/keys|volume|false" ;;
        mta) printf '%s\n' \
            "/config|volume|false" \
            "/etc/contingency/tls|bind|false" \
            "/var/spool/postfix|volume|true" ;;
        webmail) printf '%s\n' \
            "/etc/apache2/sites-enabled/000-default.conf|bind|false" \
            "/usr/local/etc/php/conf.d/zz-contingency.ini|bind|false" \
            "/usr/local/share/contingency/webmail-start|bind|false" \
            "/usr/src/roundcubemail/config/config.inc.php|bind|false" \
            "/var/roundcube/config|bind|false" \
            "/var/roundcube/db|volume|true" ;;
    esac
}

# Networks (E5-05, docs/NETWORK.md), without the project prefix, sorted.
networks_of() {
    case "$1" in
        admin) echo "admin" ;;
        imap) echo "mailbox" ;;
        dkim) echo "signing" ;;
        mta) echo "edge mailbox signing" ;;
        webmail) echo "mailbox web" ;;
    esac
}

# Published container ports, and the settings variable of their address.
port_of() {
    case "$1" in
        admin) echo "8080/tcp CONTINGENCY_ADMIN_BIND 127.0.0.1:8080" ;;
        mta) echo "25/tcp CONTINGENCY_SMTP_BIND -" ;;
        webmail) echo "80/tcp CONTINGENCY_WEBMAIL_BIND -" ;;
        *) echo "" ;;
    esac
}

sorted() { tr ' ' '\n' | sed '/^$/d' | sort | tr '\n' ' ' | sed 's/ $//'; }

# ---- the checks --------------------------------------------------------------

echo "Hardening audit of project $PROJECT ($(date -u +%Y-%m-%dT%H:%M:%SZ))"

for svc in $SERVICES; do
    c=$(docker ps -q --filter "label=com.docker.compose.project=$PROJECT" \
        --filter "label=com.docker.compose.service=$svc" | head -n 1)
    if [ -z "$c" ]; then
        fail "$svc: no running container"
        continue
    fi
    i() { docker inspect --format "$1" "$c"; }

    # Capabilities: drop all, add exactly the documented set.
    drop=$(i '{{range .HostConfig.CapDrop}}{{.}} {{end}}' | sed 's/CAP_//g' | sorted)
    [ "$drop" = "ALL" ] && pass "$svc: drops all capabilities" \
        || fail "$svc: capability drop is '$drop', expected ALL"
    add=$(i '{{range .HostConfig.CapAdd}}{{.}} {{end}}' | sed 's/CAP_//g' | sorted)
    want=$(caps_of "$svc" | sorted)
    [ "$add" = "$want" ] && pass "$svc: capabilities = ${want:-(none)}" \
        || fail "$svc: capabilities are '${add:-(none)}', expected '${want:-(none)}'"

    # No new privileges; the default system call filter and access profile kept.
    secopt=$(i '{{range .HostConfig.SecurityOpt}}{{.}} {{end}}')
    case " $secopt " in
        *" no-new-privileges:true "*|*" no-new-privileges "*) pass "$svc: no new privileges" ;;
        *) fail "$svc: no-new-privileges is not set" ;;
    esac
    case "$secopt" in
        *unconfined*) fail "$svc: a security profile is disabled ($secopt)" ;;
        *) pass "$svc: default seccomp and AppArmor profiles kept" ;;
    esac

    # Read-only root with exactly the documented memory file systems.
    [ "$(i '{{.HostConfig.ReadonlyRootfs}}')" = "true" ] && pass "$svc: read-only root file system" \
        || fail "$svc: the root file system is writable"
    tmp=$(i '{{range $k, $v := .HostConfig.Tmpfs}}{{$k}} {{end}}' | sorted)
    want=$(tmpfs_of "$svc" | sorted)
    [ "$tmp" = "$want" ] && pass "$svc: writable paths = $want" \
        || fail "$svc: writable memory paths are '$tmp', expected '$want'"

    # User (the root start of the mail services is the documented exception).
    user=$(i '{{.Config.User}}')
    want=$(user_of "$svc")
    if [ "$user" = "$want" ]; then
        if [ -z "$want" ]; then pass "$svc: starts as root (documented exception)"; else pass "$svc: runs as $want"; fi
    else
        fail "$svc: user is '${user:-root}', expected '${want:-root (documented exception)}'"
    fi

    # Limits.
    pids=$(i '{{.HostConfig.PidsLimit}}')
    [ "$pids" = "$(pids_of "$svc")" ] && pass "$svc: process limit $pids" \
        || fail "$svc: process limit is '$pids', expected $(pids_of "$svc")"
    mem=$(i '{{.HostConfig.Memory}}')
    swap=$(i '{{.HostConfig.MemorySwap}}')
    if [ "${mem:-0}" -gt 0 ] && [ "$swap" = "$mem" ]; then
        pass "$svc: memory limit $((mem / 1048576)) MB, no swap beyond it"
    else
        fail "$svc: memory limit '$mem', swap limit '$swap' (both must be set and equal)"
    fi

    # Mounts: the exact list; the Docker socket only in admin.
    got=$(i '{{range .Mounts}}{{.Destination}}|{{.Type}}|{{.RW}}{{"\n"}}{{end}}' | sed '/^$/d' | sort)
    want=$(mounts_of "$svc" | sort)
    if [ "$got" = "$want" ]; then
        pass "$svc: mounts as documented ($(echo "$want" | wc -l | tr -d ' '))"
    else
        extra=$(printf '%s\n' "$got" | grep -vxF "$want")
        missing=$(printf '%s\n' "$want" | grep -vxF "$got")
        fail "$svc: mounts differ; unexpected: [$(echo "$extra" | tr "\n" " ")] missing: [$(echo "$missing" | tr "\n" " ")]"
    fi
    if [ "$svc" != admin ] && echo "$got" | grep -q "docker.sock"; then
        fail "$svc: has the Docker socket (only admin may)"
    fi

    # Privileged, host namespaces, devices.
    [ "$(i '{{.HostConfig.Privileged}}')" = "false" ] && pass "$svc: not privileged" \
        || fail "$svc: runs privileged"
    ns=$(i 'net={{.HostConfig.NetworkMode}} pid={{.HostConfig.PidMode}} ipc={{.HostConfig.IpcMode}} uts={{.HostConfig.UTSMode}}')
    case "$ns" in
        *=host*) fail "$svc: uses a host namespace ($ns)" ;;
        *) pass "$svc: no host network, process or IPC namespace" ;;
    esac
    [ "$(i '{{len .HostConfig.Devices}}')" = "0" ] && pass "$svc: no devices" \
        || fail "$svc: has devices"

    # Networks: exactly the documented ones (E5-05).
    nets=$(i '{{range $k, $v := .NetworkSettings.Networks}}{{$k}} {{end}}' \
        | tr ' ' '\n' | sed -n "s/^$PROJECT_NET_PREFIX//p" | sort | tr '\n' ' ' | sed 's/ $//')
    want=$(networks_of "$svc")
    [ "$nets" = "$want" ] && pass "$svc: networks $want" \
        || fail "$svc: networks are '$nets', expected '$want'"

    # Published ports: exactly the documented one, at the configured address.
    ports=$(i '{{range $k, $v := .HostConfig.PortBindings}}{{$k}}={{range $v}}{{.HostIp}}:{{.HostPort}}{{end}} {{end}}' | sorted)
    # shellcheck disable=SC2046 # the three words of port_of
    set -- $(port_of "$svc")
    if [ "$#" -eq 0 ]; then
        [ -z "$ports" ] && pass "$svc: publishes no port" || fail "$svc: publishes $ports (it must publish none)"
    else
        key=$1 var=$2 default=$3
        addr=$(env_value "$var")
        [ -z "$addr" ] && [ "$default" != "-" ] && addr=$default
        case "$ports" in
            "$key="*" "*) fail "$svc: publishes more than $key ($ports)" ;;
            "$key="*)
                bound=${ports#"$key="}
                if [ -n "$addr" ] && [ "$bound" != "$addr" ]; then
                    fail "$svc: $key is published at $bound, the settings say $addr"
                else
                    pass "$svc: publishes only $key at $bound"
                fi ;;
            *) fail "$svc: publishes '$ports', expected only $key" ;;
        esac
    fi

    # Logs, restart policy, pinned image.
    log=$(i '{{.HostConfig.LogConfig.Type}} {{index .HostConfig.LogConfig.Config "max-size"}} {{index .HostConfig.LogConfig.Config "max-file"}}')
    [ "$log" = "json-file 10m 5" ] && pass "$svc: log limit 10m x 5" \
        || fail "$svc: log settings are '$log', expected 'json-file 10m 5'"
    [ "$(i '{{.HostConfig.RestartPolicy.Name}}')" = "unless-stopped" ] && pass "$svc: restart unless-stopped" \
        || fail "$svc: restart policy is '$(i '{{.HostConfig.RestartPolicy.Name}}')'"
    image=$(i '{{.Config.Image}}')
    case "$image" in
        *@sha256:*) pass "$svc: image pinned by digest" ;;
        *:latest|*:) fail "$svc: image '$image' is not pinned" ;;
        */*:*) tag=${image##*:}
            case "$tag" in
                */*) fail "$svc: image '$image' has no tag" ;;
                *) pass "$svc: image pinned by tag $tag" ;;
            esac ;;
        *) fail "$svc: image '$image' is not pinned" ;;
    esac
done

# The mailbox and signing networks have no route out (E5-05).
for n in mailbox signing; do
    [ "$(docker network inspect -f '{{.Internal}}' "${PROJECT_NET_PREFIX}$n" 2>/dev/null)" = "true" ] \
        && pass "network $n: internal" || fail "network $n: not internal (or missing)"
done

# No extra containers in the project.
extra=""
for name in $(docker ps -a --filter "label=com.docker.compose.project=$PROJECT" \
    --format '{{.Label "com.docker.compose.service"}}' | sort -u); do
    case " $SERVICES ${AUDIT_ALLOW_EXTRA:-} " in
        *" $name "*) ;;
        *) extra="$extra $name" ;;
    esac
done
[ -z "$extra" ] && pass "project: no container other than the five services" \
    || fail "project: extra containers:$extra"

echo "$CHECKS checks, $FAILS failed"
exit "$FAILS"
