#!/bin/sh
# builder.sh (ticket E5-09, test only): runs INSIDE the build host (a
# Docker-in-Docker container standing in for the release pipeline). It
# publishes the test releases' images to a local registry (standing in for
# ghcr.io), then makes each release with release/make-release.sh exactly as
# the release workflow does, bundle included.
#
#   sh /src/prototype/tests/e5-09/builder.sh   (/work: base-images.tar in,
#                                               /work/releases/<v>/ out)
# The test releases (docs/FINDINGS-E5.md, E5-09):
#   0.1.0   the current images (schema 1), webmail 1.7.6
#   0.2.0   admin of schema 2 (the test migration), every image changed,
#           webmail 1.7.6; upgrade from 0.1.0
#   0.3.0   the images of 0.2.0 but the webmail (the repository's pin, 1.7.7):
#           a single-component release; upgrade from 0.2.0 only
#   0.2.90  0.2.0 with an mta whose health check fails
#   0.2.91  0.2.0 with an admin whose migration fails
#   0.2.92  0.2.0 with an extra published port (verification fails)
set -eu
cd /src
R=127.0.0.1:5000/antervel/contingencia
B=ghcr.io/antervel/contingencia
REGISTRY_IMAGE=registry@sha256:a3d8aaa63ed8681a604f1dea0aa03f100d5895b6a58ace528858a7b332415373
W176=docker.io/roundcube/roundcubemail@sha256:a70c78b630dd451ffad076ffcbc49407edee83615b5dcdfcb99c4b6aefad9afa
WPIN=docker.io/$(sed -n 's/^ *image: *\(roundcube\/roundcubemail@sha256:[0-9a-f]*\).*/\1/p' compose.release.yaml)

docker load -q -i /work/base-images.tar
docker network create rel >/dev/null 2>&1 || true
docker rm -f src >/dev/null 2>&1 || true
docker run -d --name src --network rel -p 127.0.0.1:5000:5000 "$REGISTRY_IMAGE" >/dev/null
i=0; until wget -q -O /dev/null http://127.0.0.1:5000/v2/ || [ $i -gt 30 ]; do sleep 1; i=$((i+1)); done

derive() { # BASE NAME VERSION [DOCKERFILE LINES]: a changed image, pushed
    { echo "FROM $1"; echo "LABEL org.opencontainers.image.version=$3"; printf '%b' "${4:-}"; } \
        | docker build -q -t "$R/$2:$3" - >/dev/null
    docker push -q "$R/$2:$3" >/dev/null
}
same() { # FROM_VERSION NAME VERSION: the same image (same digest) under a new tag
    docker tag "$R/$2:$1" "$R/$2:$3"
    docker push -q "$R/$2:$3" >/dev/null
}
for n in admin dkim imap mta; do derive "$B/$n:0.0.0-local" "$n" 0.1.0; done
derive contingency-e509-admin-schema2 admin 0.2.0
for n in dkim imap mta; do derive "$B/$n:0.0.0-local" "$n" 0.2.0; done
for n in admin dkim imap mta; do same 0.2.0 "$n" 0.3.0; done
for n in admin dkim imap; do same 0.2.0 "$n" 0.2.90; done
derive "$B/mta:0.0.0-local" mta 0.2.90 'RUN printf "#!/bin/sh\\necho broken on purpose\\nexit 1\\n" > /usr/local/bin/healthcheck\n'
for n in dkim imap mta; do same 0.2.0 "$n" 0.2.91; done
derive contingency-e509-admin-schema2 admin 0.2.91 'ENV CONTINGENCY_TEST_MIGRATION_FAIL=1\n'
for n in admin dkim imap mta; do same 0.2.0 "$n" 0.2.92; done
echo "images published to $R"

notes() { # VERSION TEXT
    sed "s/^# Release X.Y.Z (YYYY-MM-DD)/# Release $1 (test release)/" release/RELEASE-NOTES.template.md > "/tmp/notes-$1.md"
    printf '\n## Test release\n\n%s\n' "$2" >> "/tmp/notes-$1.md"
}
make() { # VERSION WEBMAIL MIN
    rm -rf "/work/releases/$1"
    sh release/make-release.sh --version "$1" --ref "$1" --source "$R" --commit "test-$1" \
        --webmail "$2" --upgrade-from-min "$3" --notes "/tmp/notes-$1.md" --out "/work/releases/$1" \
        --source-map 127.0.0.1:5000=src:5000 --insecure-source --network rel
}
notes 0.1.0 "The base release (schema 1)."
make 0.1.0 "$W176" 0.1.0
notes 0.2.0 "State schema 1 to 2 (the test migration: an added optional field). Mail and queue formats unchanged."
make 0.2.0 "$W176" 0.1.0
notes 0.3.0 "Only the webmail image changes (1.7.6 to 1.7.7). Upgrade from 0.2.0."
make 0.3.0 "$WPIN" 0.2.0
notes 0.2.90 "Broken on purpose: the mta health check fails."
make 0.2.90 "$W176" 0.1.0
notes 0.2.91 "Broken on purpose: the state migration fails."
make 0.2.91 "$W176" 0.1.0
notes 0.2.92 "Broken on purpose: an extra published port, the verification fails."
make 0.2.92 "$W176" 0.1.0
# 0.2.92: the extra port, put into the kit after the release was made, and the
# bundle made again from that kit (a test release only).
k=/work/releases/0.2.92/contingency-0.2.92
# shellcheck disable=SC2016 # a literal ${...} in the file
sed -i 's|^\(      - "\${CONTINGENCY_WEBMAIL_BIND[^"]*"\)$|\1\n      - "127.0.0.1:8099:80"|' "$k/compose.release.yaml"
grep -q '127.0.0.1:8099:80' "$k/compose.release.yaml" || { echo "the extra port was not added" >&2; exit 1; }
sh install/bundle/make-bundle.sh --manifest "$k/release-manifest.txt" --kit "$k" --out /work/releases/0.2.92/contingency-0.2.92.bundle \
    --source-map 127.0.0.1:5000=src:5000 --insecure-source --network rel
echo "BUILT: $(find /work/releases -mindepth 1 -maxdepth 1 -exec basename {} \; | sort | tr '\n' ' ')"
