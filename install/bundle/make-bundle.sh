#!/bin/sh
# make-bundle.sh (ticket E5-09): make a release's offline bundle, one file
# that holds everything an installation with no registry and no internet
# needs: the release's images, the installer kit and the documents.
#
#   sh install/bundle/make-bundle.sh --manifest FILE --out FILE [options]
#
#   --manifest FILE   the release manifest (release-manifest.txt); the images
#                     are copied BY THE DIGESTS it lists
#   --kit DIR         the release's kit folder (default: the manifest's
#                     folder): install/, compose.release.yaml, webmail/,
#                     docs/; it is put in the bundle as it is
#   --out FILE        the bundle to write (contingency-<version>.bundle);
#                     FILE.sha256 is written beside it
#   --source-map A=B  read the images of registry A from B instead (tests:
#                     a registry reached under another name); repeatable
#   --insecure-source the source registry speaks plain HTTP (tests only)
#   --network NET     the Docker network the source registry is reached on
#                     (default: a new one; the internet as usual)
#
# Layout of the bundle (a tar file, not compressed: the images are):
#   contingency-<version>/            the kit, as released
#   contingency-<version>/images/     BUNDLE.txt, registry-image.tar (a
#                                     registry, by fingerprint) and
#                                     registry-storage.tar (its image store,
#                                     holding exactly the manifest's images)
#   contingency-<version>/SHA256SUMS  every file above
# Each image's digest is checked after the copy: it must equal the manifest's.
# Needs: docker, network access to the source registries. Changes nothing on
# this host but its image list (the crane and registry images).
#
# Exit status: 0 written; 1 failed (nothing is left behind); 2 usage.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=install/lib/common.sh
. "$here/../lib/common.sh"

# Pinned tools (docs/RELEASE.md): a registry (distribution 2.8.3) and crane.
REGISTRY_IMAGE=registry@sha256:a3d8aaa63ed8681a604f1dea0aa03f100d5895b6a58ace528858a7b332415373
REGISTRY_NAME=contingency-bundle-registry:2.8.3
CRANE_IMAGE=gcr.io/go-containerregistry/crane@sha256:e78770b31258a3846f878036d9c1f63fbe4c871f9f56990bf77fd95c013e3c1b

manifest=""; kit=""; out=""; maps=""; insecure=""; net=""
usage() { sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'; }
while [ $# -gt 0 ]; do
    case "$1" in
        --manifest) manifest=${2:?}; shift 2 ;;
        --kit) kit=${2:?}; shift 2 ;;
        --out) out=${2:?}; shift 2 ;;
        --source-map) maps="$maps ${2:?}"; shift 2 ;;
        --insecure-source) insecure=--insecure; shift ;;
        --network) net=${2:?}; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done
{ [ -n "$manifest" ] && [ -n "$out" ]; } || { usage >&2; exit 2; }
[ -r "$manifest" ] || { echo "no manifest: $manifest" >&2; exit 2; }
[ -n "$kit" ] || kit=$(dirname "$manifest")
[ -r "$kit/compose.release.yaml" ] || { echo "$kit holds no compose.release.yaml" >&2; exit 2; }

field() { sed -n "s/^$1=//p" "$2" | head -n 1; }
release=$(field release "$manifest")
[ -n "$release" ] || { echo "the manifest names no release" >&2; exit 2; }
images=$(sed -n 's/^image\.[a-z]*=//p' "$manifest")

stage=""; reg=""; vol=""; made_net=""
cleanup() {
    [ -z "$reg" ] || docker rm -f "$reg" >/dev/null 2>&1 || true
    [ -z "$vol" ] || docker volume rm "$vol" >/dev/null 2>&1 || true
    [ -z "$made_net" ] || docker network rm "$made_net" >/dev/null 2>&1 || true
    [ -z "$stage" ] || rm -rf "$stage"
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP
die() { echo "FAILED: $*" >&2; rm -f "$out" "$out.sha256"; exit 1; }

stage=$(mktemp -d "${TMPDIR:-/var/tmp}/contingency-make-bundle.XXXXXX")
top=$stage/contingency-$release
mkdir -p "$top"
# The kit as released (an images/ folder from an earlier bundle excluded).
(cd "$kit" && tar -cf - --exclude=./images .) | (cd "$top" && tar -xf -)
cp "$manifest" "$top/release-manifest.txt"
mkdir -p "$top/images"

# The registry that will serve the images on the installation host.
docker image inspect "$REGISTRY_IMAGE" >/dev/null 2>&1 || docker pull -q "$REGISTRY_IMAGE" >/dev/null || die "cannot get $REGISTRY_IMAGE"
docker image inspect "$CRANE_IMAGE" >/dev/null 2>&1 || docker pull -q "$CRANE_IMAGE" >/dev/null || die "cannot get $CRANE_IMAGE"
docker tag "$REGISTRY_IMAGE" "$REGISTRY_NAME"
docker save -o "$top/images/registry-image.tar" "$REGISTRY_NAME" || die "cannot save the registry image"

if [ -z "$net" ]; then
    net=contingency-make-bundle-$$
    docker network create "$net" >/dev/null
    made_net=$net
fi
vol=contingency-make-bundle-$$
reg=contingency-make-bundle-$$
docker volume create "$vol" >/dev/null
docker run -d --name "$reg" --network "$net" -v "$vol:/var/lib/registry" "$REGISTRY_IMAGE" >/dev/null || die "the bundle registry does not start"

cred=""
cfg=${DOCKER_CONFIG:-$HOME/.docker}
[ ! -r "$cfg/config.json" ] || cred="-v $cfg/config.json:/creds/config.json:ro -e DOCKER_CONFIG=/creds"
crane() { # shellcheck disable=SC2086
    docker run --rm --network "$net" $cred --entrypoint /ko-app/crane "$CRANE_IMAGE" "$@"
}

for ref in $images; do
    name=${ref%@*}; digest=${ref##*@}
    path=${name#*/}
    src=$ref
    for m in $maps; do
        from=${m%%=*}; to=${m#*=}
        case "$src" in "$from"/*) src="$to/${src#"$from"/}" ;; esac
    done
    dst=$reg:5000/$path:release-$release
    echo "copying $path@$digest"
    # shellcheck disable=SC2086
    crane copy $insecure "$src" "$dst" --insecure >/dev/null 2>&1 \
        || crane copy $insecure "$src" "$dst" --insecure || die "cannot copy $src"
    got=$(crane digest --insecure "$dst") || die "cannot read back $dst"
    [ "$got" = "$digest" ] || die "$path: the copy has the digest $got, the manifest lists $digest"
done

docker stop "$reg" >/dev/null
docker run --rm -v "$vol:/var/lib/registry" --entrypoint tar "$REGISTRY_IMAGE" -cf - -C /var/lib/registry . \
    > "$top/images/registry-storage.tar" || die "cannot save the image store"

{
    echo "# The offline bundle of a release (install/bundle/, docs/RELEASE.md)."
    echo "format=1"
    echo "release=$release"
    echo "registry_image=$REGISTRY_NAME"
    echo "registry_fingerprint=$(image_fingerprint "$REGISTRY_NAME")"
    for ref in $images; do echo "image=$ref"; done
} > "$top/images/BUNDLE.txt"

(cd "$top" && find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while read -r f; do sha256sum "$f"; done) > "$top/SHA256SUMS"
mkdir -p "$(dirname "$out")"
tar -cf "$out" -C "$stage" "contingency-$release" || die "cannot write $out"
(cd "$(dirname "$out")" && sha256sum "$(basename "$out")") > "$out.sha256"
size=$(du -m "$out" | cut -f1)
echo "WRITTEN $out (${size} MB), $(printf '%s\n' "$images" | wc -l | tr -d ' ') images, and $out.sha256"
