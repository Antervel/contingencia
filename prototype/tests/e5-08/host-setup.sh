#!/bin/sh
# host-setup.sh (ticket E5-08, test only): runs INSIDE a clean test host (the
# Docker-in-Docker container of kit.sh) and puts there what an installer
# brings: the release files in /opt/contingency, a settings file, and a mail
# certificate with its chain (a test authority). Also the certificate
# variants of the failure cases. Every value is a test value.
set -eu
umask 022
mkdir -p /opt/contingency
cp -r /src/compose.release.yaml /src/webmail /src/install /opt/contingency/
rm -f /opt/contingency/install/test.env

c=/etc/contingency/cert
v=/etc/contingency/cert-variants
mkdir -p "$c" "$v"
chmod 700 /etc/contingency
cd "$v"
# A test authority, an intermediate, and leaf certificates.
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 3650 -subj "/CN=Kit Test Root" \
    -addext basicConstraints=critical,CA:true -addext keyUsage=critical,keyCertSign,cRLSign 2>/dev/null
openssl req -newkey rsa:2048 -nodes -keyout int.key -out int.csr -subj "/CN=Kit Test Intermediate" 2>/dev/null
printf 'basicConstraints=critical,CA:true\nkeyUsage=critical,keyCertSign,cRLSign\n' > int.ext
openssl x509 -req -in int.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out int.pem -days 3650 -extfile int.ext 2>/dev/null
leaf() { # NAME HOST [x509 options...]
    name=$1; host=$2; shift 2
    openssl req -newkey rsa:2048 -nodes -keyout "$name.key" -out "$name.csr" -subj "/CN=$host" 2>/dev/null
    printf 'subjectAltName=DNS:%s\nextendedKeyUsage=serverAuth\n' "$host" > "$name.ext"
    openssl x509 -req -in "$name.csr" -CA int.pem -CAkey int.key -CAcreateserial -out "$name.pem" -extfile "$name.ext" "$@" 2>/dev/null
    cat "$name.pem" int.pem > "$name-fullchain.pem"
    chmod 600 "$name.key"
}
leaf good backup.client.test -days 365
leaf expired backup.client.test -not_before 20250101000000Z -not_after 20250201000000Z
leaf other other-host.client.test -days 365
cp good-fullchain.pem "$c/fullchain.pem"
cp good.key "$c/privkey.pem"
chmod 600 "$c/privkey.pem"

gid=$(stat -c %g /var/run/docker.sock)
cat > /etc/contingency/.env <<EOF
# Test settings of the E5-08 kit harness (fake values).
COMPOSE_PROJECT_NAME=contingency
CONTINGENCY_INTERNAL_DOMAIN=copies.invalid
CONTINGENCY_TAG=${KIT_TAG:-0.0.0-local}
CONTINGENCY_PUBLIC_HOSTNAME=backup.client.test
CONTINGENCY_SMTP_BIND=127.0.0.1:25
CONTINGENCY_WEBMAIL_BIND=127.0.0.1:8081
CONTINGENCY_TRUSTED_PROXY=192.0.2.20
DOCKER_GID=$gid
CONTINGENCY_TLS_CERT=$c/fullchain.pem
CONTINGENCY_TLS_KEY=$c/privkey.pem
CONTINGENCY_TLS_DIR=/etc/contingency/tls
CONTINGENCY_SECRETS_DIR=/etc/contingency/secrets
EOF
chmod 600 /etc/contingency/.env
echo "host ready: release files in /opt/contingency, settings /etc/contingency/.env, docker group $gid"
