# validate.sh (Epic 5, ticket E5-01): checks an install-time settings file
# before anything starts. Sourced by preflight.sh and install.sh (E5-08); it
# changes nothing.
#
#   . install/lib/validate.sh
#   validate_env_file /path/to/.env      # prints ERROR/WARNING lines
#   echo "$VALIDATE_ERRORS errors, $VALIDATE_WARNINGS warnings"
#
# The file is parsed, never sourced: a value cannot run a command. Every
# message names the variable and says how to fix it.
#
# Test hooks (used by install/tests/test-validate.sh, never in production):
#   VALIDATE_RUNNING_FILE  a file of KEY=VALUE lines that stands for the running
#                          installation instead of asking Docker
#   VALIDATE_NO_DOCKER=1   do not ask Docker anything
#   VALIDATE_NO_PORTS=1    skip the "port in use" check
# Set by preflight.sh before an installation (E5-08):
#   VALIDATE_TLS_DIR_LATER=1  a missing TLS folder or mail.pem is a warning:
#                             install.sh installs them from the certificate

VALIDATE_ERRORS=0
VALIDATE_WARNINGS=0

# Every variable the template knows (an unknown one is probably a typo).
VALIDATE_KNOWN="COMPOSE_PROJECT_NAME CONTINGENCY_INTERNAL_DOMAIN CONTINGENCY_TAG
CONTINGENCY_PUBLIC_HOSTNAME CONTINGENCY_SMTP_BIND CONTINGENCY_WEBMAIL_BIND
CONTINGENCY_TRUSTED_PROXY DOCKER_GID CONTINGENCY_TLS_CERT CONTINGENCY_TLS_KEY
CONTINGENCY_ADMIN_BIND CONTINGENCY_SECRETS_DIR CONTINGENCY_MESSAGE_SIZE_LIMIT
CONTINGENCY_LANGUAGE TZ CONTINGENCY_LOG_LEVEL CONTINGENCY_TLS_DIR CONTINGENCY_MAIN_TLS
CONTINGENCY_IMAGE_MIRROR"

VALIDATE_REQUIRED="COMPOSE_PROJECT_NAME CONTINGENCY_INTERNAL_DOMAIN CONTINGENCY_TAG
CONTINGENCY_PUBLIC_HOSTNAME CONTINGENCY_SMTP_BIND CONTINGENCY_WEBMAIL_BIND
CONTINGENCY_TRUSTED_PROXY DOCKER_GID CONTINGENCY_TLS_CERT CONTINGENCY_TLS_KEY
CONTINGENCY_TLS_DIR"

# The settings that cannot change on an installed appliance.
VALIDATE_FIXED="COMPOSE_PROJECT_NAME CONTINGENCY_INTERNAL_DOMAIN"

v_error() {
    echo "ERROR   $1: $2"
    VALIDATE_ERRORS=$((VALIDATE_ERRORS + 1))
}

v_warn() {
    echo "WARNING $1: $2"
    VALIDATE_WARNINGS=$((VALIDATE_WARNINGS + 1))
}

# The value of a setting read from the file (empty when unset).
v_get() {
    eval "printf '%s' \"\${cfg_$1:-}\""
}

v_set() {
    eval "cfg_$1=\$2"
}

# The permission bits of a file, as octal digits ("640").
v_mode() {
    stat -c %a "$1" 2>/dev/null || stat -f %Lp "$1" 2>/dev/null
}

# Whether the "others" (and "group") permission digits allow reading.
v_others_can_read() {
    m=$(v_mode "$1")
    o=$(printf '%s' "$m" | tail -c 1)
    case "$o" in 4|5|6|7) return 0 ;; esac
    return 1
}

v_group_can_read() {
    m=$(v_mode "$1")
    g=$(printf '%s' "$m" | tail -c 2 | head -c 1)
    case "$g" in 4|5|6|7) return 0 ;; esac
    return 1
}

# A domain name by the rules of the state layer: lower-case labels of
# letters, digits and inner hyphens, at least two labels, 253 characters
# at most.
v_is_domain() {
    d=$1
    [ -n "$d" ] && [ "${#d}" -le 253 ] || return 1
    case "$d" in *.*) ;; *) return 1 ;; esac
    printf '%s\n' "$d" | grep -Eq '^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$'
}

v_is_ipv4() {
    printf '%s\n' "$1" | grep -Eq '^((25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\.){3}(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])$'
}

v_is_ipv6() {
    printf '%s\n' "$1" | grep -Eq '^[0-9A-Fa-f:]*:[0-9A-Fa-f:.]*$'
}

# Splits "address:port" or "[ipv6]:port"; sets v_addr and v_port.
v_split_bind() {
    case "$1" in
        \[*\]:*)
            v_addr=${1%%]:*}; v_addr=${v_addr#[}
            v_port=${1##*]:}
            ;;
        *:*)
            v_addr=${1%:*}
            v_port=${1##*:}
            ;;
        *) return 1 ;;
    esac
}

v_check_bind() {
    name=$1
    value=$(v_get "$name")
    [ -n "$value" ] || return 0
    if ! v_split_bind "$value"; then
        v_error "$name" "\"$value\" is not address:port (for example 192.0.2.10:25)"
        return
    fi
    if ! v_is_ipv4 "$v_addr" && ! v_is_ipv6 "$v_addr"; then
        v_error "$name" "\"$v_addr\" is not an IP address (a host name is not accepted here)"
        return
    fi
    case "$v_port" in
        ''|*[!0-9]*) v_error "$name" "the port \"$v_port\" is not a number"; return ;;
    esac
    if [ "$v_port" -lt 1 ] || [ "$v_port" -gt 65535 ]; then
        v_error "$name" "the port $v_port is outside 1-65535"
        return
    fi
    # IPv4 only (E5-05, docs/NETWORK.md): the firewall template has no IPv6
    # rules, so a port published on IPv6 would bypass them.
    if v_is_ipv6 "$v_addr"; then
        v_error "$name" "\"$v_addr\" is an IPv6 address; this version supports IPv4 only (docs/NETWORK.md)"
        return
    fi
    if [ "$v_addr" = "0.0.0.0" ]; then
        v_warn "$name" "$value listens on every address of the host; give one address unless that is intended"
    fi
    v_binds="$v_binds $name=$v_addr:$v_port"
}

# Whether something on this host already listens on the TCP port.
v_port_in_use() {
    port=$1
    if command -v ss >/dev/null 2>&1; then
        ss -Hltn 2>/dev/null | awk '{print $4}' | grep -Eq "[:.]$port\$"
    elif command -v netstat >/dev/null 2>&1; then
        netstat -ltn 2>/dev/null | awk '{print $4}' | grep -Eq "[:.]$port\$"
    elif [ -r /proc/net/tcp ]; then
        # The kernel's socket table: state 0A is LISTEN, the port is hex.
        hex=$(printf '%04X' "$port")
        cat /proc/net/tcp /proc/net/tcp6 2>/dev/null |
            awk -v p=":$hex" '$4 == "0A" && substr($2, length($2) - 4) == p { found = 1 } END { exit !found }'
    else
        return 2
    fi
}

# The running installation's value of a fixed setting, or nothing.
v_running_value() {
    if [ -n "${VALIDATE_RUNNING_FILE:-}" ]; then
        sed -n "s/^$1=//p" "$VALIDATE_RUNNING_FILE" | head -n 1
        return
    fi
    [ "${VALIDATE_NO_DOCKER:-}" = 1 ] && return
    command -v docker >/dev/null 2>&1 || return
    # The admin container of an installed appliance (any project name).
    cid=$(docker ps -a --filter label=com.docker.compose.service=admin \
        --format '{{.ID}} {{.Image}}' 2>/dev/null | grep '/contingencia/admin' | head -n 1 | cut -d' ' -f1)
    [ -n "$cid" ] || return
    case "$1" in
        COMPOSE_PROJECT_NAME)
            docker inspect --format '{{index .Config.Labels "com.docker.compose.project"}}' "$cid" 2>/dev/null
            ;;
        *)
            docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$cid" 2>/dev/null |
                sed -n "s/^$1=//p" | head -n 1
            ;;
    esac
}

v_installed() {
    [ -n "$(v_running_value COMPOSE_PROJECT_NAME)" ]
}

v_check_tls() {
    cert=$(v_get CONTINGENCY_TLS_CERT)
    key=$(v_get CONTINGENCY_TLS_KEY)
    host=$(v_get CONTINGENCY_PUBLIC_HOSTNAME)
    [ -n "$cert" ] && [ -n "$key" ] || return 0
    cert_ok=1
    if [ ! -r "$cert" ]; then
        v_error CONTINGENCY_TLS_CERT "$cert does not exist or cannot be read"
        cert_ok=0
    fi
    if [ ! -r "$key" ]; then
        v_error CONTINGENCY_TLS_KEY "$key does not exist or cannot be read"
        return
    fi
    if v_others_can_read "$key"; then
        v_error CONTINGENCY_TLS_KEY "$key is readable by every user of the host; run: chmod 600 $key"
    elif v_group_can_read "$key"; then
        v_warn CONTINGENCY_TLS_KEY "$key is readable by its group; owner-only (chmod 600) is recommended"
    fi
    [ "$cert_ok" = 1 ] || return
    if ! command -v openssl >/dev/null 2>&1; then
        v_warn CONTINGENCY_TLS_CERT "openssl is not installed: the certificate was not checked"
        return
    fi
    if ! openssl x509 -noout -in "$cert" >/dev/null 2>&1; then
        v_error CONTINGENCY_TLS_CERT "$cert is not a PEM certificate"
        return
    fi
    if ! openssl x509 -noout -checkend 0 -in "$cert" >/dev/null 2>&1; then
        v_error CONTINGENCY_TLS_CERT "$cert has expired ($(openssl x509 -noout -enddate -in "$cert" | cut -d= -f2)); install a renewed certificate"
    elif ! openssl x509 -noout -checkend 1814400 -in "$cert" >/dev/null 2>&1; then
        v_warn CONTINGENCY_TLS_CERT "$cert expires within 21 days ($(openssl x509 -noout -enddate -in "$cert" | cut -d= -f2))"
    fi
    start=$(openssl x509 -noout -startdate -in "$cert" | cut -d= -f2)
    if [ -n "$start" ] && command -v date >/dev/null 2>&1; then
        s=$(date -d "$start" +%s 2>/dev/null || true)
        if [ -n "$s" ] && [ "$s" -gt "$(date +%s)" ]; then
            v_error CONTINGENCY_TLS_CERT "$cert is not valid yet (from $start); check the host clock"
        fi
    fi
    if [ -n "$host" ] && ! openssl x509 -noout -checkhost "$host" -in "$cert" 2>/dev/null | grep -q 'does match'; then
        v_error CONTINGENCY_TLS_CERT "$cert does not name $host (CONTINGENCY_PUBLIC_HOSTNAME); use a certificate issued for that name"
    fi
    cert_pub=$(openssl x509 -noout -pubkey -in "$cert" 2>/dev/null)
    key_pub=$(openssl pkey -pubout -in "$key" 2>/dev/null || true)
    if [ -z "$key_pub" ]; then
        v_error CONTINGENCY_TLS_KEY "$key is not a readable private key (PEM, without a pass phrase)"
    elif [ "$cert_pub" != "$key_pub" ]; then
        v_error CONTINGENCY_TLS_KEY "$key does not belong to $cert (CONTINGENCY_TLS_CERT); use the key the certificate was issued for"
    fi
}

# The appliance's TLS folder (ticket E5-04): mail.pem, the key and its chain
# written by install/tls/reload-hook.sh, must be there and private; it should
# hold the certificate that CONTINGENCY_TLS_CERT names.
v_check_tls_dir() {
    dir=$(v_get CONTINGENCY_TLS_DIR)
    [ -n "$dir" ] || return 0
    if [ ! -d "$dir" ] && [ "${VALIDATE_TLS_DIR_LATER:-}" = 1 ]; then
        v_warn CONTINGENCY_TLS_DIR "$dir does not exist yet; install.sh creates it and installs the certificate"
        return
    fi
    if [ ! -d "$dir" ]; then
        v_error CONTINGENCY_TLS_DIR "$dir does not exist; create it (mkdir -m 700 $dir), then run install/tls/reload-hook.sh"
        return
    fi
    if v_others_can_read "$dir"; then
        v_warn CONTINGENCY_TLS_DIR "$dir can be read by every user of the host; run: chmod 700 $dir"
    fi
    pem="$dir/mail.pem"
    if [ ! -f "$pem" ] && [ "${VALIDATE_TLS_DIR_LATER:-}" = 1 ]; then
        v_warn CONTINGENCY_TLS_DIR "$pem is not installed yet; install.sh installs it from CONTINGENCY_TLS_CERT"
        return
    fi
    if [ ! -f "$pem" ]; then
        v_error CONTINGENCY_TLS_DIR "$pem is not installed (the mta does not start without it); run install/tls/reload-hook.sh --env <this file>"
        return
    fi
    if v_others_can_read "$pem"; then
        v_error CONTINGENCY_TLS_DIR "$pem holds the private key and is readable by every user of the host; run: chmod 600 $pem"
    fi
    cert=$(v_get CONTINGENCY_TLS_CERT)
    if [ -r "$pem" ] && [ -r "$cert" ] && command -v openssl >/dev/null 2>&1; then
        a=$(openssl x509 -noout -fingerprint -sha256 -in "$pem" 2>/dev/null)
        b=$(openssl x509 -noout -fingerprint -sha256 -in "$cert" 2>/dev/null)
        if [ -n "$b" ] && [ "$a" != "$b" ]; then
            v_warn CONTINGENCY_TLS_DIR "$pem is not the certificate of CONTINGENCY_TLS_CERT (renewed?); run install/tls/reload-hook.sh"
        fi
    fi
}

v_check_secrets_dir() {
    dir=$(v_get CONTINGENCY_SECRETS_DIR)
    [ -n "$dir" ] || dir=./secrets
    file="$dir/admin-password"
    [ -e "$file" ] || return 0
    if [ ! -r "$file" ]; then
        v_warn CONTINGENCY_SECRETS_DIR "$file cannot be read by this user (the admin service reads it as uid 9999)"
        return
    fi
    if v_others_can_read "$file"; then
        v_error CONTINGENCY_SECRETS_DIR "$file is readable by every user of the host; run: chown 9999:9999 $file && chmod 400 $file"
    fi
    first=$(head -n 1 "$file" | tr -d '\r')
    if [ "${#first}" -lt 10 ]; then
        v_error CONTINGENCY_SECRETS_DIR "the initial administrator password in $file is shorter than 10 characters"
    fi
    if v_installed; then
        v_warn CONTINGENCY_SECRETS_DIR "$file still exists on an installed appliance; delete it (the password is stored hashed)"
    fi
}

# validate_env_file FILE: checks every setting; the counts are left in
# VALIDATE_ERRORS and VALIDATE_WARNINGS.
validate_env_file() {
    file=$1
    VALIDATE_ERRORS=0
    VALIDATE_WARNINGS=0
    v_binds=""
    if [ ! -r "$file" ]; then
        v_error "(file)" "$file does not exist or cannot be read"
        return
    fi
    if v_others_can_read "$file"; then
        v_warn "(file)" "$file is readable by every user of the host; run: chmod 600 $file"
    fi

    # Parse KEY=VALUE lines (optional quotes; comments and blank lines skipped).
    n=0
    while IFS= read -r line || [ -n "$line" ]; do
        n=$((n + 1))
        line=$(printf '%s' "$line" | tr -d '\r')
        case "$line" in ''|'#'*) continue ;; esac
        case "$line" in
            *-----BEGIN*|*PRIVATE\ KEY*)
                v_error "(line $n)" "the file contains key material; secrets belong in files named by their path"
                continue
                ;;
        esac
        key=${line%%=*}
        value=${line#*=}
        if [ "$key" = "$line" ] || ! printf '%s\n' "$key" | grep -Eq '^[A-Za-z_][A-Za-z0-9_]*$'; then
            v_error "(line $n)" "not a KEY=VALUE line"
            continue
        fi
        case "$value" in
            \"*\") value=${value#\"}; value=${value%\"} ;;
            \'*\') value=${value#\'}; value=${value%\'} ;;
        esac
        case " $(printf '%s' "$VALIDATE_KNOWN" | tr '
' ' ') " in
            *" $key "*) ;;
            *)
                case "$key" in
                    *PASSWORD*|*SECRET*|*TOKEN*)
                        v_error "$key" "a secret must not be in this file; put it in a file under CONTINGENCY_SECRETS_DIR"
                        ;;
                    *) v_warn "$key" "not a known setting (a typo?); it is ignored" ;;
                esac
                continue
                ;;
        esac
        v_set "$key" "$value"
    done < "$file"

    for name in $VALIDATE_REQUIRED; do
        if [ -z "$(v_get "$name")" ]; then
            v_error "$name" "is required and missing; see install/.env.example"
        fi
    done

    p=$(v_get COMPOSE_PROJECT_NAME)
    if [ -n "$p" ] && ! printf '%s\n' "$p" | grep -Eq '^[a-z0-9][a-z0-9_-]*$'; then
        v_error COMPOSE_PROJECT_NAME "\"$p\" may only hold lower-case letters, digits, \"-\" and \"_\""
    fi

    l=$(v_get CONTINGENCY_INTERNAL_DOMAIN)
    if [ -n "$l" ]; then
        if ! v_is_domain "$l"; then
            v_error CONTINGENCY_INTERNAL_DOMAIN "\"$l\" is not a valid domain name (lower case, for example copies.invalid)"
        else
            case "$l" in
                *.invalid|*.test|*.example|*.localhost|*.internal|*.local) ;;
                *) v_warn CONTINGENCY_INTERNAL_DOMAIN "\"$l\" is not under a reserved top-level domain (.invalid is recommended): mail for it must never reach the internet" ;;
            esac
        fi
    fi

    h=$(v_get CONTINGENCY_PUBLIC_HOSTNAME)
    if [ -n "$h" ] && ! v_is_domain "$h"; then
        v_error CONTINGENCY_PUBLIC_HOSTNAME "\"$h\" is not a valid host name (lower case, for example backup.example.com)"
    fi
    if [ -n "$h" ] && [ "$h" = "$l" ]; then
        v_error CONTINGENCY_INTERNAL_DOMAIN "must differ from CONTINGENCY_PUBLIC_HOSTNAME"
    fi

    t=$(v_get CONTINGENCY_TAG)
    case "$t" in
        '') ;;
        latest|stable|main|edge)
            v_error CONTINGENCY_TAG "\"$t\" is not pinned; give a release version (for example 1.0.0) or a full commit hash" ;;
        *)
            if ! printf '%s\n' "$t" | grep -Eq '^([0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?|[0-9a-f]{40}|e1-13-tmp-[0-9a-f]{40})$'; then
                v_warn CONTINGENCY_TAG "\"$t\" is neither a release version nor a full commit hash"
            fi ;;
    esac

    g=$(v_get DOCKER_GID)
    case "$g" in
        '') ;;
        *[!0-9]*) v_error DOCKER_GID "\"$g\" is not a number; run: stat -c %g /var/run/docker.sock" ;;
        *)
            if [ -S /var/run/docker.sock ]; then
                real=$(stat -c %g /var/run/docker.sock 2>/dev/null || true)
                if [ -n "$real" ] && [ "$real" != "$g" ]; then
                    v_warn DOCKER_GID "is $g, but the Docker socket of this host belongs to group $real"
                fi
            fi ;;
    esac

    tp=$(v_get CONTINGENCY_TRUSTED_PROXY)
    if [ -n "$tp" ]; then
        case "$tp" in
            */*) v_error CONTINGENCY_TRUSTED_PROXY "\"$tp\" is a range; give the one address of the web terminator" ;;
            *)
                if ! v_is_ipv4 "$tp" && ! v_is_ipv6 "$tp"; then
                    v_error CONTINGENCY_TRUSTED_PROXY "\"$tp\" is not an IP address (a name is not accepted: it could resolve to something else)"
                elif [ "$tp" = "0.0.0.0" ] || [ "$tp" = "::" ]; then
                    v_error CONTINGENCY_TRUSTED_PROXY "\"$tp\" would trust every sender's forwarding headers"
                fi ;;
        esac
    fi

    for name in CONTINGENCY_SMTP_BIND CONTINGENCY_WEBMAIL_BIND CONTINGENCY_ADMIN_BIND; do
        v_check_bind "$name"
    done
    if [ -z "$(v_get CONTINGENCY_ADMIN_BIND)" ]; then
        v_binds="$v_binds CONTINGENCY_ADMIN_BIND=127.0.0.1:8080"
    fi
    # Two settings on the same port (and overlapping address) conflict.
    i=0
    for a in $v_binds; do
        i=$((i + 1))
        j=0
        for b in $v_binds; do
            j=$((j + 1))
            [ "$j" -gt "$i" ] || continue
            an=${a%%=*}; aa=${a#*=}; bn=${b%%=*}; ba=${b#*=}
            ap=${aa##*:}; bp=${ba##*:}
            [ "$ap" = "$bp" ] || continue
            ah=${aa%:*}; bh=${ba%:*}
            if [ "$ah" = "$bh" ] || [ "$ah" = 0.0.0.0 ] || [ "$bh" = 0.0.0.0 ]; then
                v_error "$bn" "uses port $bp, as $an does"
            fi
        done
    done
    # A port already taken on this host (only before the appliance runs: its
    # own ports are taken once it does).
    if [ "${VALIDATE_NO_PORTS:-}" != 1 ] && ! v_installed; then
        for b in $v_binds; do
            bn=${b%%=*}; bp=${b##*:}
            v_port_in_use "$bp"
            case $? in
                0) v_error "$bn" "port $bp is already in use on this host; free it or choose another port" ;;
                2) v_warn "$bn" "cannot check whether port $bp is free (neither ss nor netstat is installed)"; break ;;
            esac
        done
    fi

    v_check_tls
    v_check_tls_dir

    mt=$(v_get CONTINGENCY_MAIN_TLS)
    case "$mt" in
        ''|may|encrypt|verify) ;;
        *) v_error CONTINGENCY_MAIN_TLS "\"$mt\" is not one of may, encrypt, verify" ;;
    esac

    # The registry name the images are found under (E5-09): a host name or
    # address, with an optional port, and nothing else.
    im=$(v_get CONTINGENCY_IMAGE_MIRROR)
    case "$im" in
        '') ;;
        */*|*[!A-Za-z0-9.:-]*) v_error CONTINGENCY_IMAGE_MIRROR "\"$im\" is not a registry host (HOST or HOST:PORT, for example 127.0.0.1:47500)" ;;
    esac

    m=$(v_get CONTINGENCY_MESSAGE_SIZE_LIMIT)
    case "$m" in
        '') ;;
        *[!0-9]*) v_error CONTINGENCY_MESSAGE_SIZE_LIMIT "\"$m\" is not a number of bytes" ;;
        *)
            if [ "$m" -lt 1000000 ] || [ "$m" -gt 104857600 ]; then
                v_warn CONTINGENCY_MESSAGE_SIZE_LIMIT "$m bytes is unusual (expected between 1 MB and 100 MB)"
            fi ;;
    esac

    lang=$(v_get CONTINGENCY_LANGUAGE)
    if [ -n "$lang" ] && ! printf '%s\n' "$lang" | grep -Eq '^[a-z]{2,3}(_[A-Z]{2})?$'; then
        v_error CONTINGENCY_LANGUAGE "\"$lang\" is not a language code such as en_US"
    fi

    tz=$(v_get TZ)
    if [ -n "$tz" ] && [ -d /usr/share/zoneinfo ] && [ ! -e "/usr/share/zoneinfo/$tz" ]; then
        v_warn TZ "\"$tz\" is not a known time zone (for example UTC or Europe/Madrid)"
    fi

    lv=$(v_get CONTINGENCY_LOG_LEVEL)
    case "$lv" in
        ''|error|warn|info|debug|trace) ;;
        *) v_error CONTINGENCY_LOG_LEVEL "\"$lv\" is not one of error, warn, info, debug" ;;
    esac

    v_check_secrets_dir

    # A fixed setting may not change on an installed appliance.
    for name in $VALIDATE_FIXED; do
        want=$(v_get "$name")
        have=$(v_running_value "$name")
        if [ -n "$have" ] && [ -n "$want" ] && [ "$have" != "$want" ]; then
            v_error "$name" "the installed appliance uses \"$have\"; it cannot be changed to \"$want\" (a migration, see the operator guide)"
        fi
    done
}
