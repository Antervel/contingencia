#!/bin/sh
# Generate a self-signed TLS certificate for the webmail test host (Epic 3, ticket E3-02).
# Test material only: not for production use, not for public use.
set -e
DIR="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$DIR/certs"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 \
    -keyout "$DIR/certs/webmail.test.key" \
    -out "$DIR/certs/webmail.test.pem" \
    -subj "/CN=webmail.test" \
    -addext "subjectAltName=DNS:webmail.test,DNS:terminator,DNS:webmail,DNS:localhost,IP:127.0.0.1"
chmod 600 "$DIR/certs/webmail.test.key"
echo "certificate generated: $DIR/certs/webmail.test.pem"
