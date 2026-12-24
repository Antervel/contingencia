#!/bin/sh
# test-validate.sh (Epic 5, ticket E5-01): the acceptance cases of the settings
# check. Each case breaks one value of a correct settings file and expects an
# error that names the variable. Needs openssl; run as a normal user (root
# can read any file, which hides the unreadable-file case).
#
#   sh install/tests/test-validate.sh
#
# Exit code 0 when every case behaves as expected.
set -u

here=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=install/lib/validate.sh
. "$here/lib/validate.sh"

work=$(mktemp -d)
trap 'kill $listener 2>/dev/null; rm -rf "$work"' EXIT
listener=""
failures=0
cases=0
export VALIDATE_NO_DOCKER=1

# --- A small test certificate authority and its certificates --------------
cd "$work" || exit 1
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 2 \
    -subj "/CN=Contingency test CA" 2>/dev/null
issue() { # name host [startdate enddate]
    openssl req -newkey rsa:2048 -nodes -keyout "$1.key" -out "$1.csr" -subj "/CN=$2" 2>/dev/null
    printf 'subjectAltName=DNS:%s\n' "$2" > "$1.ext"
    if [ "$#" -eq 4 ]; then
        mkdir -p ca/new; : > ca/index.txt; echo 01 > ca/serial
        cat > ca.cnf <<EOF
[ca]
default_ca = test
[test]
dir = $work/ca
database = \$dir/index.txt
new_certs_dir = \$dir/new
serial = \$dir/serial
default_md = sha256
policy = any
copy_extensions = copy
[any]
commonName = supplied
EOF
        openssl ca -batch -config ca.cnf -cert ca.pem -keyfile ca.key -in "$1.csr" \
            -out "$1.pem" -startdate "$3" -enddate "$4" -extfile "$1.ext" -notext 2>/dev/null
    else
        openssl x509 -req -in "$1.csr" -CA ca.pem -CAkey ca.key -CAcreateserial \
            -out "$1.pem" -days 2 -extfile "$1.ext" 2>/dev/null
    fi
    chmod 600 "$1.key"
}
issue good backup.example.com
issue other other.example.com
issue expired backup.example.com 20200101000000Z 20200102000000Z
chmod 644 ca.key
# The appliance's TLS folder with the good certificate installed (E5-04).
mkdir -m 700 tls
{ cat good.key; cat good.pem; } > tls/mail.pem
chmod 600 tls/mail.pem

# A settings file with only the required values filled in (from the template).
make_env() {
    grep -E '^[A-Z_]+=' "$here/.env.example" |
        sed -e "s|^CONTINGENCY_TLS_CERT=.*|CONTINGENCY_TLS_CERT=$work/good.pem|" \
            -e "s|^CONTINGENCY_TLS_KEY=.*|CONTINGENCY_TLS_KEY=$work/good.key|" \
            -e "s|^CONTINGENCY_TLS_DIR=.*|CONTINGENCY_TLS_DIR=$work/tls|" \
            -e "s|^CONTINGENCY_SMTP_BIND=.*|CONTINGENCY_SMTP_BIND=127.0.0.1:39025|" \
            -e "s|^CONTINGENCY_WEBMAIL_BIND=.*|CONTINGENCY_WEBMAIL_BIND=127.0.0.1:39081|" \
            -e "s|^CONTINGENCY_TAG=.*|CONTINGENCY_TAG=1.0.0|" \
            -e "s|^DOCKER_GID=.*|DOCKER_GID=$(stat -c %g /var/run/docker.sock 2>/dev/null || echo 998)|" \
            > "$work/test.env"
    echo "CONTINGENCY_SECRETS_DIR=$work/secrets" >> "$work/test.env"
    chmod 600 "$work/test.env"
}

# set_value NAME VALUE: replaces (or adds) one setting.
set_value() {
    grep -v "^$1=" "$work/test.env" > "$work/t" || true
    [ -n "$2" ] && echo "$1=$2" >> "$work/t"
    mv "$work/t" "$work/test.env"
    chmod 600 "$work/test.env"
}

# expect NAME DESCRIPTION: the check must report an error for NAME.
expect() {
    cases=$((cases + 1))
    out=$(validate_env_file "$work/test.env")
    if printf '%s\n' "$out" | grep -q "^ERROR   $1:"; then
        echo "PASS  $2"
        printf '%s\n' "$out" | grep "^ERROR   $1:" | head -n 1 | sed 's/^/        /'
    else
        echo "FAIL  $2 (no error for $1)"
        printf '%s\n' "$out" | sed 's/^/        /'
        failures=$((failures + 1))
    fi
}

# expect_warn NAME DESCRIPTION: a warning (not an error) for NAME.
expect_warn() {
    cases=$((cases + 1))
    out=$(validate_env_file "$work/test.env")
    if printf '%s\n' "$out" | grep -q "^WARNING $1:" && ! printf '%s\n' "$out" | grep -q '^ERROR'; then
        echo "PASS  $2"
        printf '%s\n' "$out" | grep "^WARNING $1:" | head -n 1 | sed 's/^/        /'
    else
        echo "FAIL  $2 (no warning for $1, or an error)"
        printf '%s\n' "$out" | sed 's/^/        /'
        failures=$((failures + 1))
    fi
}

clean() {
    cases=$((cases + 1))
    out=$(validate_env_file "$work/test.env")
    if printf '%s\n' "$out" | grep -q '^ERROR'; then
        echo "FAIL  $1"
        printf '%s\n' "$out" | sed 's/^/        /'
        failures=$((failures + 1))
    else
        echo "PASS  $1"
    fi
}

make_env
mkdir -p "$work/secrets"
clean "the template with only the required values passes"

make_env; set_value CONTINGENCY_TRUSTED_PROXY ""
expect CONTINGENCY_TRUSTED_PROXY "a missing required value"

make_env; set_value CONTINGENCY_INTERNAL_DOMAIN "Copies_Invalid"
expect CONTINGENCY_INTERNAL_DOMAIN "an invalid name for L"

make_env
openssl s_server -quiet -accept 39025 -cert good.pem -key good.key >/dev/null 2>&1 &
listener=$!
sleep 1
expect CONTINGENCY_SMTP_BIND "a port in use"
kill "$listener" 2>/dev/null; wait "$listener" 2>/dev/null; listener=""

make_env; set_value CONTINGENCY_TLS_CERT "$work/missing.pem"
expect CONTINGENCY_TLS_CERT "an unreadable certificate (missing)"

make_env; cp good.pem unreadable.pem; chmod 000 unreadable.pem
set_value CONTINGENCY_TLS_CERT "$work/unreadable.pem"
expect CONTINGENCY_TLS_CERT "an unreadable certificate (no permission)"

make_env; set_value CONTINGENCY_TLS_CERT "$work/other.pem"; set_value CONTINGENCY_TLS_KEY "$work/other.key"
expect CONTINGENCY_TLS_CERT "a certificate for another host name"

make_env; set_value CONTINGENCY_TLS_CERT "$work/expired.pem"; set_value CONTINGENCY_TLS_KEY "$work/expired.key"
expect CONTINGENCY_TLS_CERT "an expired certificate"

make_env; set_value CONTINGENCY_TLS_KEY "$work/other.key"
expect CONTINGENCY_TLS_KEY "a certificate that does not match its key"

make_env; set_value DOCKER_GID "docker"
expect DOCKER_GID "a non-numeric group number"

make_env; set_value CONTINGENCY_TAG "latest"
expect CONTINGENCY_TAG "an unpinned image tag"

make_env
printf 'COMPOSE_PROJECT_NAME=contingencia\nCONTINGENCY_INTERNAL_DOMAIN=old.invalid\n' > "$work/running"
VALIDATE_RUNNING_FILE="$work/running"; export VALIDATE_RUNNING_FILE
expect CONTINGENCY_INTERNAL_DOMAIN "a changed fixed value on an existing installation"
unset VALIDATE_RUNNING_FILE

make_env; printf 'Example-initial-pass-1\n' > "$work/secrets/admin-password"; chmod 644 "$work/secrets/admin-password"
expect CONTINGENCY_SECRETS_DIR "a world-readable secret file"
chmod 400 "$work/secrets/admin-password"
clean "the same secret file with mode 0400 passes"
rm -f "$work/secrets/admin-password"

make_env; chmod 644 good.key
expect CONTINGENCY_TLS_KEY "a world-readable private key"
chmod 600 good.key

make_env; echo "CONTINGENCY_ADMIN_PASSWORD=Example-pass-123" >> "$work/test.env"
expect CONTINGENCY_ADMIN_PASSWORD "a password written in the settings file"

make_env; set_value CONTINGENCY_WEBMAIL_BIND "127.0.0.1:39025"
expect CONTINGENCY_WEBMAIL_BIND "two settings on the same port"

make_env; set_value CONTINGENCY_SMTP_BIND "[2001:db8::10]:25"
expect CONTINGENCY_SMTP_BIND "an IPv6 address to publish on (E5-05)"

make_env; set_value CONTINGENCY_WEBMAIL_BIND "0.0.0.0:39081"
expect_warn CONTINGENCY_WEBMAIL_BIND "every address of the host (E5-05)"

make_env; set_value CONTINGENCY_TRUSTED_PROXY "terminator.example.com"
expect CONTINGENCY_TRUSTED_PROXY "a terminator given by name"

make_env; set_value CONTINGENCY_TLS_DIR "$work/no-such-folder"
expect CONTINGENCY_TLS_DIR "a missing TLS folder (E5-04)"

make_env; mv tls/mail.pem tls/mail.pem.away
expect CONTINGENCY_TLS_DIR "a TLS folder without mail.pem (E5-04)"
mv tls/mail.pem.away tls/mail.pem

make_env; chmod 644 tls/mail.pem
expect CONTINGENCY_TLS_DIR "a world-readable mail.pem (E5-04)"
chmod 600 tls/mail.pem

make_env; set_value CONTINGENCY_MAIN_TLS "required"
expect CONTINGENCY_MAIN_TLS "an unknown TLS level for main (E5-04)"

make_env; set_value CONTINGENCY_MAIN_TLS "verify"
clean "the TLS level verify for main passes (E5-04)"

echo
echo "$((cases - failures)) of $cases cases as expected"
[ "$failures" -eq 0 ]
