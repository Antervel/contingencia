#!/bin/sh
# reload-hook.sh (Epic 5, ticket E5-04): installs a mail TLS certificate and
# makes the running mail server use it, without losing or refusing mail.
#
#   install/tls/reload-hook.sh [--env FILE] [CERT KEY]
#
# CERT is the certificate with its intermediate certificates (full chain, PEM),
# KEY its private key (PEM, unencrypted). Without them, the paths of
# CONTINGENCY_TLS_CERT and CONTINGENCY_TLS_KEY in the settings file are used.
# The settings file (default: .env in the current folder) gives the TLS folder
# (CONTINGENCY_TLS_DIR), the public host name, the project and the port.
# Relative paths are read from the current folder: run it from the appliance
# folder (the one with compose.release.yaml and .env).
#
# The client's certificate tooling calls it after each renewal, for example
# certbot: --deploy-hook "cd /opt/contingencia && install/tls/reload-hook.sh
# $RENEWED_LINEAGE/fullchain.pem $RENEWED_LINEAGE/privkey.pem". The installer runs it once
# before the first start.
#
# Steps:
#   1. Validate the new files (the checks of install/preflight.sh: readable,
#      a certificate for the public host name, valid now, the key matches).
#      Anything wrong: refuse, change nothing.
#   2. Install them atomically: key and chain in one file (mail.pem), written
#      beside the old one and renamed over it. The old file is kept as
#      mail.pem.previous.
#   3. If the mail server runs: check it sees the new file, reload it (a reload
#      keeps the sessions in progress; never a restart), then check that port
#      25 serves the new certificate. If it does not, the previous file is put
#      back and the server reloaded again.
#
# Exit codes: 0 installed (and served), 1 refused (nothing changed), 2 usage,
# 3 not served (the previous certificate was restored).
# Needs openssl and, for step 3, docker. It never prints the key.
set -u

here=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=install/lib/validate.sh
. "$here/lib/validate.sh"

env_file=.env
while [ $# -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?--env needs a file}; shift 2 ;;
        -h|--help) sed -n '2,34p' "$0"; exit 0 ;;
        -*) echo "reload-hook: unknown option $1" >&2; exit 2 ;;
        *) break ;;
    esac
done
if [ $# -ne 0 ] && [ $# -ne 2 ]; then
    echo "usage: reload-hook.sh [--env FILE] [CERT KEY]" >&2
    exit 2
fi

say() { echo "reload-hook: $*"; }

# The settings this hook needs, read (never sourced) from the settings file.
setting() {
    sed -n "s/^$1=//p" "$env_file" | tail -n 1 | tr -d '\r' | sed -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/"
}
if [ ! -r "$env_file" ]; then
    say "the settings file $env_file cannot be read"
    exit 2
fi
h_cert=${1:-$(setting CONTINGENCY_TLS_CERT)}
h_key=${2:-$(setting CONTINGENCY_TLS_KEY)}
h_dir=$(setting CONTINGENCY_TLS_DIR)
h_host=$(setting CONTINGENCY_PUBLIC_HOSTNAME)
project=$(setting COMPOSE_PROJECT_NAME)
bind=$(setting CONTINGENCY_SMTP_BIND)
# Relative paths are relative to the current folder: run the hook from the
# appliance folder (the one with compose.release.yaml), as Compose reads them.
for v in h_cert h_key h_dir h_host; do
    eval "val=\$$v"
    if [ -z "$val" ]; then
        say "missing value: ${v#h_} (give CERT KEY, or set it in $env_file)"
        exit 2
    fi
done
if ! command -v openssl >/dev/null 2>&1; then
    say "openssl is required to check the certificate; nothing changed"
    exit 1
fi

# --- 1. Validate ------------------------------------------------------------
v_set CONTINGENCY_TLS_CERT "$h_cert"
v_set CONTINGENCY_TLS_KEY "$h_key"
v_set CONTINGENCY_PUBLIC_HOSTNAME "$h_host"
VALIDATE_ERRORS=0
# shellcheck disable=SC2034 # read by validate.sh
VALIDATE_WARNINGS=0
v_check_tls
if [ -d "$h_dir" ] && v_others_can_read "$h_dir"; then
    v_warn CONTINGENCY_TLS_DIR "$h_dir can be read by every user of the host; run: chmod 700 $h_dir"
fi
if [ ! -d "$h_dir" ]; then
    v_error CONTINGENCY_TLS_DIR "$h_dir does not exist; create it: mkdir -m 700 $h_dir"
fi
if [ "$VALIDATE_ERRORS" -gt 0 ]; then
    say "refused: $VALIDATE_ERRORS error(s); the installed certificate is unchanged"
    exit 1
fi
count=$(grep -c -- '-----BEGIN CERTIFICATE-----' "$h_cert")
if [ "$count" -lt 2 ]; then
    subject=$(openssl x509 -noout -subject -nameopt RFC2253 -in "$h_cert" | sed 's/^subject=//')
    issuer=$(openssl x509 -noout -issuer -nameopt RFC2253 -in "$h_cert" | sed 's/^issuer=//')
    if [ "$subject" != "$issuer" ]; then
        say "warning: $h_cert holds no intermediate certificate (not a full chain); senders that verify may fail"
    fi
fi

# --- 2. Install atomically ---------------------------------------------------
target="$h_dir/mail.pem"
new="$h_dir/.mail.pem.new.$$"
old_umask=$(umask)
umask 077
trap 'rm -f "$new"' EXIT
{ cat "$h_key"; echo; cat "$h_cert"; } > "$new" || { say "cannot write in $h_dir"; exit 1; }
if ! openssl pkey -noout -in "$new" 2>/dev/null || ! openssl x509 -noout -in "$new" 2>/dev/null; then
    say "the combined file could not be read back; nothing changed"
    exit 1
fi
if [ -f "$target" ]; then
    cp -p "$target" "$h_dir/mail.pem.previous"
fi
mv -f "$new" "$target"
umask "$old_umask"
trap - EXIT
fp() { openssl x509 -noout -fingerprint -sha256 -in "$1" | sed 's/^.*=//'; }
want=$(fp "$h_cert")
say "installed $target (SHA-256 $want, valid until $(openssl x509 -noout -enddate -in "$h_cert" | cut -d= -f2))"

# --- 3. Reload the running mail server ---------------------------------------
if ! command -v docker >/dev/null 2>&1; then
    say "docker is not available: the certificate is used at the next start of the mta"
    exit 0
fi
mta=""
if [ -n "$project" ]; then
    mta=$(docker ps -q --filter "label=com.docker.compose.project=$project" \
        --filter label=com.docker.compose.service=mta 2>/dev/null | head -n 1)
fi
if [ -z "$mta" ]; then
    say "the mta is not running: the certificate is used at its next start"
    exit 0
fi

restore() {
    if [ -f "$h_dir/mail.pem.previous" ]; then
        umask 077
        cp -p "$h_dir/mail.pem.previous" "$h_dir/.mail.pem.back.$$" && mv -f "$h_dir/.mail.pem.back.$$" "$target"
        docker exec "$mta" postfix reload >/dev/null 2>&1
        say "the previous certificate is restored and the mail server reloaded"
    fi
}

host_sum=$(sha256sum "$target" | cut -d' ' -f1)
seen=""
for _ in 1 2 3 4 5; do
    seen=$(docker exec "$mta" sha256sum /etc/contingency/tls/mail.pem 2>/dev/null | cut -d' ' -f1)
    [ "$seen" = "$host_sum" ] && break
    sleep 1
done
if [ "$seen" != "$host_sum" ]; then
    say "the mta does not see the new file in its TLS folder (is CONTINGENCY_TLS_DIR the mounted folder?)"
    restore
    exit 3
fi

if ! docker exec "$mta" postfix reload >/dev/null 2>&1; then
    say "postfix reload failed"
    restore
    exit 3
fi
say "mail server reloaded (sessions in progress continue)"

# The served certificate, from the port that the internet reaches.
case "$bind" in
    "") connect=127.0.0.1:25 ;;
    0.0.0.0:*) connect="127.0.0.1:${bind##*:}" ;;
    "[::]:"*) connect="[::1]:${bind##*:}" ;;
    *) connect=$bind ;;
esac
served=""
for _ in $(seq 1 15); do
    served=$(openssl s_client -starttls smtp -connect "$connect" -servername "$h_host" </dev/null 2>/dev/null |
        openssl x509 -noout -fingerprint -sha256 2>/dev/null | sed 's/^.*=//')
    [ "$served" = "$want" ] && break
    sleep 1
done
if [ "$served" != "$want" ]; then
    say "port 25 ($connect) does not serve the new certificate (served: ${served:-nothing})"
    restore
    exit 3
fi
say "port 25 ($connect) serves the new certificate"
exit 0
