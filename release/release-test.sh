#!/bin/sh
# release-test.sh (ticket E5-09): the release workflow's test stage, as a
# script, so it runs the same in CI and by hand. In a checkout of the
# release's commit (it REPLACES compose.release.yaml there: use a throwaway
# checkout), against exactly the release's digests:
#
#   sh release/release-test.sh --release DIR
#
#   --release DIR   the output of make-release.sh (its release-manifest.txt
#                   and contingency-X.Y.Z/compose.release.yaml)
#   --suite "ARGS"  arguments for prototype/tests/run-all.sh (default: none,
#                   the full suite)
#
# Steps, the first failure stops it (exit 1): the release's definition in
# place; the stack started with the test overlay; every service runs the
# manifest's digest; the scenario suite; port 25 from the outside; the
# hardening audit of the production definition and its deliberate breaks.
# Needs: docker, python3, the test settings install/test.env.
set -eu
rel=""; suite=""
while [ $# -gt 0 ]; do
    case "$1" in
        --release) rel=${2:?}; shift 2 ;;
        --suite) suite=${2?}; shift 2 ;;
        -h|--help) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done
[ -r "$rel/release-manifest.txt" ] || { echo "--release DIR: the output of make-release.sh" >&2; exit 2; }
version=$(sed -n 's/^release=//p' "$rel/release-manifest.txt")
step() { echo "== release-test $version: $*"; }

step "the release's definition (every image by digest) in place of the repository's"
cp "$rel/contingency-$version/compose.release.yaml" compose.release.yaml
grep -E '^ *image:' compose.release.yaml
export COMPOSE_FILE=compose.release.yaml:compose.test-overlay.yaml
export COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-contingencia-release}"
# The test settings, but the project, the tag (the overlay's helper services
# use the dkim image by tag: CONTINGENCY_TAG from the caller) and the socket
# group of this host.
set -a
eval "$(grep -E '^[A-Z_]+=' install/test.env | grep -v -e '^COMPOSE_PROJECT_NAME=' -e '^CONTINGENCY_TAG=' -e '^DOCKER_GID=')"
export DOCKER_GID; DOCKER_GID=$(stat -c %g /var/run/docker.sock)
set +a
: "${CONTINGENCY_TAG:?CONTINGENCY_TAG: the tag of the overlay helper image}"
chmod 600 prototype/tls/test-privkey.pem prototype/tls/appliance/mail.pem
chmod 700 prototype/tls/appliance

step "start the release's images with the test overlay"
docker compose --profile test up -d --wait

step "every service runs the manifest's digest"
for svc in admin dkim imap mta webmail; do
    want=$(sed -n "s/^image\.${svc}=.*@//p" "$rel/release-manifest.txt")
    img=$(docker inspect -f '{{.Image}}' "$(docker compose ps -q "$svc")")
    docker image inspect -f '{{json .RepoDigests}}' "$img" | grep -q "$want" \
        || { echo "FAILED: $svc does not run $want"; exit 1; }
    echo "  $svc: $want"
done

step "the scenario suite"
# shellcheck disable=SC2086
sh prototype/tests/run-all.sh $suite || { echo "FAILED: the scenario suite"; exit 1; }

if [ -z "$suite" ]; then
    step "port 25 from the outside (TLS, matrix, open relay, floods)"
    docker build -q -t contingency-e504-client -f prototype/tests/e5-04/client.Dockerfile prototype/tests/e5-04
    docker run --rm --network host -v "$PWD:/src" contingency-e504-client bash prototype/tests/e5-04/port25-matrix.sh
    docker run --rm --network host -v "$PWD:/src" contingency-e504-client bash prototype/tests/e5-04/flood.sh
fi

step "the hardening audit of the release's definition"
docker compose --profile test down --remove-orphans
docker compose -f compose.release.yaml up -d --wait
sh install/audit-hardening.sh --project "$COMPOSE_PROJECT_NAME" --env install/test.env
COMPOSE="docker compose -f compose.release.yaml" PROJECT="$COMPOSE_PROJECT_NAME" sh install/tests/test-audit.sh
docker compose -f compose.release.yaml down -v --remove-orphans
echo "RELEASE TEST PASSED: release $version"
