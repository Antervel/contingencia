#!/bin/sh
# gate-demo.sh (ticket E5-09, test only): runs INSIDE the build host (a Linux
# engine, as the CI runner). It runs the release workflow's last two stages
# in their order, test (release/release-test.sh) then publish
# (release/make-release.sh), on release 0.1.0 of builder.sh:
#   A. with a scenario that fails on purpose: the test stage fails, and the
#      publish stage is never reached (no release files);
#   B. without it (one scenario and the audit, to keep it short; the full
#      suite runs on the laptop): the test passes, the files are made.
# In the workflow, "needs: [gate, test]" is what stops the publish job; here
# the shell's && does the same.
set -u
apk add -q --no-cache python3 >/dev/null 2>&1 || true
ws=/tmp/ws
rm -rf "$ws" /tmp/pub-A /tmp/pub-B
mkdir -p "$ws"
(cd /src && tar -cf - --exclude=./admin/target --exclude=./prototype/tests/output --exclude=./.git .) | (cd "$ws" && tar -xf -)
cd "$ws" || exit 1
export CONTINGENCY_TAG=0.0.0-local
publish() { # OUT
    sh release/make-release.sh --version 0.1.0 --ref 0.1.0 --source 127.0.0.1:5000/antervel/contingencia \
        --commit test-0.1.0 --webmail docker.io/roundcube/roundcubemail@sha256:a70c78b630dd451ffad076ffcbc49407edee83615b5dcdfcb99c4b6aefad9afa \
        --out "$1" --no-bundle --source-map 127.0.0.1:5000=src:5000 --insecure-source --network rel
}

echo "=== A. a scenario fails on purpose"
cat > prototype/tests/scenarios/99_release_gate_demo.sh <<'EOF'
#!/bin/sh
# A scenario that fails on purpose (E5-09: the release must be refused).
echo "--- 99 (E5-09): a failing scenario, on purpose"
echo "FAIL: 99 (E5-09): this scenario fails on purpose"
exit 1
EOF
if sh release/release-test.sh --release /work/releases/0.1.0 --suite "--only 99" && publish /tmp/pub-A; then
    echo "DEMO A: the release was MADE (wrong)"
else
    echo "DEMO A: the test stage failed"
fi
[ -e /tmp/pub-A ] && echo "DEMO A: release files exist (wrong)" || echo "DEMO A: REFUSED, no release file was made"
docker compose -p contingencia-release -f compose.release.yaml -f compose.test-overlay.yaml --profile test down -v --remove-orphans >/dev/null 2>&1

echo "=== B. the same without the failing scenario"
rm -f prototype/tests/scenarios/99_release_gate_demo.sh
cp /src/compose.release.yaml compose.release.yaml
if sh release/release-test.sh --release /work/releases/0.1.0 --suite "--only 21" && publish /tmp/pub-B; then
    echo "DEMO B: RELEASED: $(find /tmp/pub-B -maxdepth 1 -type f -exec basename {} \; | sort | tr '\n' ' ')"
else
    echo "DEMO B: failed (wrong)"
fi
