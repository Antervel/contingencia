#!/bin/sh
# renewal.sh (ticket E5-04, steps 5 and 6): certificate renewal under
# continuous traffic, invalid replacements, and expiry, against the test stack.
# Run from the repository root, with the images of CONTINGENCY_TAG built:
#
#   CONTINGENCY_TAG=0.0.0-local sh prototype/tests/e5-04/renewal.sh > renewal.md
#
# The stack is recreated with its own TLS folder (prototype/tests/output/e5-04/
# tls), so the committed test certificate is never touched; at the end it is
# recreated with install/test.env again. Exit code = unexpected results.
set -u
out=prototype/tests/output/e5-04
env=$out/e504.env
compose="docker compose -f compose.release.yaml -f compose.test-overlay.yaml"
mkdir -p "$out/tls"
sed "s|^CONTINGENCY_TLS_DIR=.*|CONTINGENCY_TLS_DIR=./$out/tls|" install/test.env > "$env"
src=$(pwd -W 2>/dev/null || pwd)
client() {
    MSYS_NO_PATHCONV=1 docker run --rm --network host -v "$src:/src" \
        -v /var/run/docker.sock:/var/run/docker.sock \
        -e E504_ENV="$env" -e E504_OUT="$out" -e E504_SHORT_SECONDS="${E504_SHORT_SECONDS:-240}" \
        contingency-e504-client bash prototype/tests/e5-04/renewal-inner.sh "$@"
}
bad=0
run() { client "$@"; bad=$((bad + $?)); echo; }

echo "# Certificate renewal, invalid replacements and expiry ($(date -u '+%Y-%m-%d %H:%M UTC'))"
echo
echo "Test certificates from a throwaway authority; the stack's TLS folder is"
echo "\`$out/tls\` (mode 0700 inside the client)."
echo
client certs >/dev/null
MSYS_NO_PATHCONV=1 docker run --rm -v "$src:/src" contingency-e504-client chmod 700 "$out/tls"
echo "## Install a, then start the stack on it"
# The running mta mounts another TLS folder: remove it first, so the hook
# installs without a reload (as before a first start).
$compose --env-file "$env" rm -s -f mta >/dev/null 2>&1
echo
echo '```'
client install a
echo '```'
$compose --env-file "$env" up -d --wait >/dev/null 2>&1 || { echo "the stack did not start"; exit 1; }
sleep 3
run renew
run invalid
echo "## Expiry"
echo
echo '```'
client install short
echo '```'
echo
run expiry-before
end=$(openssl x509 -noout -enddate -in "$out/certs/short.crt" | cut -d= -f2)
wait_s=$(( $(date -d "$end" +%s) + 15 - $(date +%s) ))
[ "$wait_s" -gt 0 ] && sleep "$wait_s"
echo "(waited until the short-lived certificate expired)"
echo
run expiry-after
echo "## Restore"
echo
echo '```'
client install a
echo '```'
$compose --env-file install/test.env up -d --wait >/dev/null 2>&1 || echo "the stack did not restart on install/test.env"
echo
echo "Unexpected results: $bad"
exit "$bad"
