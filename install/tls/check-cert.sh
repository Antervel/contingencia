#!/bin/sh
# check-cert.sh (Epic 5, ticket E5-04): warns before the mail TLS certificate
# expires. The monitoring check script (ticket E5-07) runs it; it can also run
# alone, for example daily from cron.
#
#   install/tls/check-cert.sh [--env FILE] [--days N] [--crit-days N]
#
# Checks the installed certificate (CONTINGENCY_TLS_DIR/mail.pem) and the one
# port 25 serves (CONTINGENCY_SMTP_BIND), which is what other mail servers see:
#   CRITICAL  expired, not valid yet, missing, or not for the public host name,
#             or expires within --crit-days (default 0: only when expired;
#             the check script of E5-07 passes 7)
#   WARNING   expires within N days (default 21), or port 25 serves another
#             certificate than the installed one (a reload was missed), or
#             port 25 cannot be checked
#   OK        otherwise
# One line per finding; exit code 0 OK, 1 WARNING, 2 CRITICAL. Run it from the
# appliance folder (relative paths in the settings file are read from there).
# Needs openssl. It reads the certificate only, never the key.
set -u

env_file=.env
days=21
crit_days=0
while [ $# -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?--env needs a file}; shift 2 ;;
        --days) days=${2:?--days needs a number}; shift 2 ;;
        --crit-days) crit_days=${2:?--crit-days needs a number}; shift 2 ;;
        -h|--help) sed -n '2,21p' "$0"; exit 0 ;;
        *) echo "check-cert: unknown argument $1" >&2; exit 2 ;;
    esac
done
case "$days$crit_days" in ''|*[!0-9]*) echo "check-cert: --days and --crit-days need a number" >&2; exit 2 ;; esac

level=0
report() { # 0|1|2 message
    case "$1" in 0) tag=OK ;; 1) tag=WARNING ;; *) tag=CRITICAL ;; esac
    echo "$tag: $2"
    [ "$1" -gt "$level" ] && level=$1
    return 0
}
setting() {
    sed -n "s/^$1=//p" "$env_file" | tail -n 1 | tr -d '\r' | sed -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/"
}
if [ ! -r "$env_file" ]; then
    echo "CRITICAL: the settings file $env_file cannot be read"
    exit 2
fi
if ! command -v openssl >/dev/null 2>&1; then
    echo "WARNING: openssl is not installed: the certificate was not checked"
    exit 1
fi
dir=$(setting CONTINGENCY_TLS_DIR)
host=$(setting CONTINGENCY_PUBLIC_HOSTNAME)
bind=$(setting CONTINGENCY_SMTP_BIND)
secs=$((days * 86400))
crit_secs=$((crit_days * 86400))

# check_cert LABEL FILE: expiry, start date and name of one certificate.
check_cert() {
    label=$1
    file=$2
    end=$(openssl x509 -noout -enddate -in "$file" 2>/dev/null | cut -d= -f2)
    if [ -z "$end" ]; then
        report 2 "$label: not a readable certificate"
        return
    fi
    if ! openssl x509 -noout -checkend 0 -in "$file" >/dev/null 2>&1; then
        report 2 "$label: EXPIRED on $end; renew it now (senders that verify refuse it; docs/RUNBOOKS.md)"
    elif [ "$crit_days" -gt 0 ] && ! openssl x509 -noout -checkend "$crit_secs" -in "$file" >/dev/null 2>&1; then
        report 2 "$label: expires on $end, within $crit_days days; renew it now"
    elif ! openssl x509 -noout -checkend "$secs" -in "$file" >/dev/null 2>&1; then
        report 1 "$label: expires on $end, within $days days; check that the renewal runs"
    else
        report 0 "$label: valid until $end"
    fi
    start=$(openssl x509 -noout -startdate -in "$file" | cut -d= -f2)
    s=$(date -d "$start" +%s 2>/dev/null || true)
    if [ -n "$s" ] && [ "$s" -gt "$(date +%s)" ]; then
        report 2 "$label: not valid until $start; check the host clock"
    fi
    if [ -n "$host" ] && ! openssl x509 -noout -checkhost "$host" -in "$file" 2>/dev/null | grep -q 'does match'; then
        report 2 "$label: does not name $host"
    fi
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
installed=""
if [ -z "$dir" ] || [ ! -r "$dir/mail.pem" ]; then
    report 2 "the installed certificate ${dir:-?}/mail.pem is missing or cannot be read (run as root?)"
else
    # The certificates only (the file also holds the key: never copied).
    openssl x509 -in "$dir/mail.pem" -out "$work/installed.pem" 2>/dev/null
    check_cert "installed certificate" "$work/installed.pem"
    installed=$(openssl x509 -noout -fingerprint -sha256 -in "$work/installed.pem" 2>/dev/null)
fi

case "$bind" in
    "") connect=127.0.0.1:25 ;;
    0.0.0.0:*) connect="127.0.0.1:${bind##*:}" ;;
    "[::]:"*) connect="[::1]:${bind##*:}" ;;
    *) connect=$bind ;;
esac
openssl s_client -starttls smtp -connect "$connect" -servername "${host:-localhost}" </dev/null 2>/dev/null |
    openssl x509 -out "$work/served.pem" 2>/dev/null
if [ ! -s "$work/served.pem" ]; then
    report 1 "port 25 ($connect) did not serve a certificate (is the mta running?)"
else
    check_cert "served on port 25" "$work/served.pem"
    served=$(openssl x509 -noout -fingerprint -sha256 -in "$work/served.pem")
    if [ -n "$installed" ] && [ "$served" != "$installed" ]; then
        report 1 "port 25 serves another certificate than the installed one; run install/tls/reload-hook.sh"
    fi
fi
exit "$level"
