#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run in containers.)
#
# clock.sh (ticket E5-07, test only): what a wrong clock on the appliance
# breaks, without moving the laptop's clock (Docker Desktop's VM clock is
# shared by every container on the laptop; moving it is for the test host).
#
#   - DKIM: a message signed with the signer's library (dkimpy) at a clock
#     moved by an offset, then verified at the real time by two independent
#     verifiers (dkimpy, OpenDKIM), as recipients would. The signature has a
#     time (t=) and no expiry (x=).
#   - TLS: a certificate issued now (as a renewal does), checked at a clock
#     moved by the same offsets (openssl verify -attime): what check-cert.sh,
#     and any client of the appliance that checks dates, would decide.
#
#   COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml STACK_ENV_FILE=install/test.env \
#       CONTINGENCY_TAG=0.0.0-local sh prototype/tests/e5-07/clock.sh
#
# Results: prototype/tests/output/e5-07/clock.txt.

set -u
TESTS_LIB_DIR="$(cd "$(dirname "$0")/../lib" && pwd)"
# shellcheck source=prototype/tests/lib/stack.sh
. "$TESTS_LIB_DIR/stack.sh"
OUT=prototype/tests/output/e5-07
mkdir -p "$OUT"
RES="$OUT/clock.txt"
TAG=${CONTINGENCY_TAG:?set CONTINGENCY_TAG}
P=$(sed -n 's/^COMPOSE_PROJECT_NAME=//p' install/test.env | tr -d '\r')
: > "$RES"
log() { echo "$*" | tee -a "$RES"; }
log "clock effects, $(date -u +%Y-%m-%dT%H:%M:%SZ)"

# The signing key of client.test, from the keys volume into the verify
# container's /tmp (never printed).
MSYS_NO_PATHCONV=1 docker run --rm --network none --user 0:0 --label com.docker.compose.project= \
    --label com.docker.compose.service= -v "${P}_dkim-keys:/v:ro" --entrypoint cat \
    "ghcr.io/antervel/contingencia/imap:$TAG" /v/client.test/client.test.key \
    | $COMPOSE exec -T verify sh -c 'cat > /tmp/clock.key'
sel=$(MSYS_NO_PATHCONV=1 docker run --rm --network none --user 0:0 --label com.docker.compose.project= \
    --label com.docker.compose.service= -v "${P}_dkim-keys:/v:ro" --entrypoint sh \
    "ghcr.io/antervel/contingencia/imap:$TAG" -c 'sed -n "s/^\([a-z0-9]*\)\._domainkey.*/\1/p" /v/client.test/client.test.txt | head -n 1')
sel=${sel:-backup}
log "=== DKIM: signed at real time + offset, verified now (selector $sel)"
for off in -259200 -600 0 300 600 39600 259200; do
    r=$($COMPOSE exec -T verify sh -c "
        printf 'From: alice@client.test\r\nTo: bob@example.test\r\nSubject: clock test\r\nDate: Tue, 29 Dec 2026 12:00:00 +0000\r\nMessage-ID: <clock-$off@client.test>\r\n\r\nclock test\r\n' > /tmp/clock.eml
        python3 -c 'import sys, time
real = time.time
time.time = lambda: real() + $off
sys.argv = [\"sign\", \"/tmp/clock.eml\", \"/tmp/clock-signed.eml\", \"--domain\", \"client.test\", \"--selector\", \"$sel\", \"--key\", \"/tmp/clock.key\"]
exec(open(\"/verify/sign_msg.py\").read())' >/dev/null 2>&1
        python3 /verify/verify_msg.py /tmp/clock-signed.eml 2>&1 | tr '\n' ' '")
    log "offset ${off}s ($(( off / 3600 )) h): $r"
done
$COMPOSE exec -T verify sh -c 'rm -f /tmp/clock.key /tmp/clock.eml /tmp/clock-signed.eml'

log "=== TLS: a certificate issued now, checked at real time + offset (openssl verify -attime)"
W="$OUT/clock-work"; mkdir -p "$W"
MSYS2_ARG_CONV_EXCL=/CN= openssl req -x509 -newkey rsa:2048 -nodes -keyout "$W/ca.key" -out "$W/ca.pem" -subj "/CN=clock test CA" -not_before 20200101000000Z -not_after 20400101000000Z >/dev/null 2>&1
MSYS2_ARG_CONV_EXCL=/CN= openssl req -newkey rsa:2048 -nodes -keyout "$W/k.pem" -out "$W/r.csr" -subj "/CN=backup.client.test" >/dev/null 2>&1
openssl x509 -req -in "$W/r.csr" -CA "$W/ca.pem" -CAkey "$W/ca.key" -CAcreateserial -out "$W/c.pem" -days 90 >/dev/null 2>&1
n=$(date +%s)
for off in -259200 -600 0 600 39600 259200 7862400; do
    r=$(openssl verify -attime $((n + off)) -CAfile "$W/ca.pem" "$W/c.pem" 2>&1 | grep -E "lookup:|: OK" | sed "s/.*lookup: //; s/.*c.pem: OK/OK/" | head -n 1)
    log "offset ${off}s ($(( off / 3600 )) h): $r"
done
rm -rf "$W"
