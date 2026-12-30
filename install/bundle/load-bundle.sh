#!/bin/sh
# load-bundle.sh (ticket E5-09): load a release's images from its offline
# bundle, with no access to any registry. Also run by install.sh and
# upgrade.sh when they are given a bundle.
#
#   sh install/bundle/load-bundle.sh [options] BUNDLE
#
#   BUNDLE           the bundle file (contingency-<version>.bundle) or the
#                    folder it was unpacked into (it holds images/BUNDLE.txt)
#   --env FILE       the settings file: CONTINGENCY_IMAGE_MIRROR is read from
#                    it, and added to it when missing (the images are then
#                    found under that name; docs/RELEASE.md)
#   --check          check the bundle (its checksums, its list) and stop:
#                    nothing is loaded
#   --keep-registry  leave the temporary registry running (tests)
#
# The order, each step refusing the bundle when it fails (exit 1, nothing
# loaded but what the steps before loaded):
#   1. the checksums FIRST: the bundle file's own (BUNDLE.sha256 or
#      <bundle>.sha256 beside it, when there is one), then every file in it
#      (SHA256SUMS);
#   2. the bundle's registry image, checked against its fingerprint;
#   3. a temporary registry on 127.0.0.1 serves the bundle's image store, and
#      each image is pulled from it BY ITS DIGEST in release-manifest.txt: the
#      engine checks the digest of everything it receives, so a damaged or
#      different image cannot load;
#   4. the temporary registry and its storage are removed (nothing else is).
# Why a registry and not "docker load": a saved image loses its registry
# digest on a standard engine (overlay2), so a definition pinned by digest
# would not find it (docs/FINDINGS-E5.md, E5-08 F4 and E5-09).
#
# Exit status: 0 loaded (or checked); 1 refused or failed; 2 usage.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=install/lib/common.sh
. "$here/../lib/common.sh"

DEFAULT_MIRROR=127.0.0.1:47500
env_file=""
check_only=0
keep=0
bundle=""
usage() { sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'; }
while [ $# -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?}; shift 2 ;;
        --check) check_only=1; shift ;;
        --keep-registry) keep=1; shift ;;
        -h|--help) usage; exit 0 ;;
        -*) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
        *) [ -z "$bundle" ] || { echo "one bundle only" >&2; exit 2; }; bundle=$1; shift ;;
    esac
done
[ -n "$bundle" ] || { usage >&2; exit 2; }
[ -e "$bundle" ] || { echo "no such bundle: $bundle" >&2; exit 2; }

fail() { echo "REFUSED: $*" >&2; exit 1; }
work=""
reg=""
vol=""
cleanup() {
    if [ "$keep" = 0 ]; then
        [ -z "$reg" ] || docker rm -f "$reg" >/dev/null 2>&1 || true
        [ -z "$vol" ] || docker volume rm "$vol" >/dev/null 2>&1 || true
    fi
    [ -z "$work" ] || rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP

# ---- 1. checksums first ------------------------------------------------------
if [ -f "$bundle" ]; then
    for side in "$bundle.sha256" "$(dirname "$bundle")/BUNDLE.sha256"; do
        [ -r "$side" ] || continue
        want=$(awk -v f="$(basename "$bundle")" '$2 == f || $2 == "*" f { print $1 }' "$side" | head -n 1)
        [ -n "$want" ] || continue
        have=$(sha256sum "$bundle" | cut -d' ' -f1)
        [ "$have" = "$want" ] || fail "$bundle does not match its checksum in $side: copy it again"
        echo "the bundle file matches $side"
    done
    work=$(mktemp -d "${TMPDIR:-/var/tmp}/contingency-bundle.XXXXXX")
    tar -xf "$bundle" -C "$work" 2>/dev/null || fail "$bundle cannot be unpacked (damaged or incomplete): copy it again"
    dir=$(find "$work" -mindepth 2 -maxdepth 3 -name BUNDLE.txt -path '*/images/*' | head -n 1)
    [ -n "$dir" ] || fail "$bundle is not a release bundle (no images/BUNDLE.txt)"
    dir=$(dirname "$(dirname "$dir")")
else
    dir=$(cd "$bundle" && pwd)
fi
[ -r "$dir/SHA256SUMS" ] || fail "$dir/SHA256SUMS is missing: the bundle is incomplete"
[ -r "$dir/images/BUNDLE.txt" ] || fail "$dir/images/BUNDLE.txt is missing: the bundle is incomplete"
if ! out=$(cd "$dir" && sha256sum -c --quiet SHA256SUMS 2>&1); then
    printf '%s\n' "$out" | head -n 5 >&2
    fail "a file of the bundle does not match its checksum (above): copy the bundle again"
fi
echo "every file of the bundle matches SHA256SUMS"

manifest=$dir/release-manifest.txt
[ -r "$manifest" ] || fail "release-manifest.txt is missing"
field() { sed -n "s/^$1=//p" "$2" | head -n 1; }
release=$(field release "$manifest")
images=$(sed -n 's/^image\.[a-z]*=//p' "$manifest")
{ [ -n "$release" ] && [ -n "$images" ]; } || fail "release-manifest.txt lists no release or no image"
# The bundle must hold the release of its manifest.
[ "$(field release "$dir/images/BUNDLE.txt")" = "$release" ] || fail "images/BUNDLE.txt is not of release $release"
echo "release $release: $(printf '%s\n' "$images" | wc -l | tr -d ' ') images"
if [ "$check_only" = 1 ]; then
    printf '%s\n' "$images" | sed 's/^/  /'
    echo "CHECKED (nothing loaded)"
    exit 0
fi

# ---- 2. the registry image -----------------------------------------------------
docker info >/dev/null 2>&1 || fail "the Docker daemon does not answer"
mirror=$DEFAULT_MIRROR
if [ -n "$env_file" ]; then
    KIT_ENV=$env_file
    m=$(env_value CONTINGENCY_IMAGE_MIRROR)
    [ -z "$m" ] || mirror=$m
fi
case "$mirror" in
    127.*:[0-9]*|localhost:[0-9]*) ;;
    *) fail "CONTINGENCY_IMAGE_MIRROR=$mirror: a bundle loads through a registry on this host only (127.0.0.1:PORT)" ;;
esac
port=${mirror##*:}

reg_ref=$(field registry_image "$dir/images/BUNDLE.txt")
reg_fp=$(field registry_fingerprint "$dir/images/BUNDLE.txt")
docker load -q -i "$dir/images/registry-image.tar" >/dev/null || fail "the bundle's registry image cannot be loaded"
[ "$(image_fingerprint "$reg_ref")" = "$reg_fp" ] || fail "the bundle's registry image is not the one it lists"

# ---- 3. serve the image store, pull each image by digest ------------------------
vol=contingency-bundle-load-$$
reg=contingency-bundle-load-$$
docker volume create "$vol" >/dev/null
docker run --rm -i -v "$vol:/var/lib/registry" --entrypoint tar "$reg_ref" -xf - -C /var/lib/registry \
    < "$dir/images/registry-storage.tar" || fail "the image store cannot be unpacked"
docker run -d --name "$reg" -p "127.0.0.1:$port:5000" -v "$vol:/var/lib/registry" "$reg_ref" >/dev/null \
    || fail "the temporary registry cannot start on 127.0.0.1:$port (in use? set another port in CONTINGENCY_IMAGE_MIRROR)"
i=0
until docker exec "$reg" wget -q -O /dev/null http://127.0.0.1:5000/v2/ 2>/dev/null; do
    i=$((i + 1)); [ "$i" -lt 30 ] || fail "the temporary registry does not answer"
    sleep 1
done
loaded=""
for ref in $images; do
    # ref is HOST/PATH@sha256:...; the bundle serves PATH.
    path=${ref#*/}
    local_ref=$mirror/$path
    if docker image inspect "$local_ref" >/dev/null 2>&1; then
        echo "  present  $local_ref"
    elif docker pull -q "$local_ref" >/dev/null 2>&1; then
        echo "  loaded   $local_ref"
    else
        fail "the bundle does not hold ${path%@*} at the digest the release lists (${ref##*@}): it is not this release's image; get the bundle again"
    fi
    loaded="$loaded $local_ref"
done

# ---- 4. the settings file --------------------------------------------------------
if [ -n "$env_file" ] && [ -z "$(env_value CONTINGENCY_IMAGE_MIRROR)" ]; then
    {
        echo ""
        echo "# Added by load-bundle.sh (E5-09): the images come from the offline"
        echo "# bundle, under this name (docs/RELEASE.md)."
        echo "CONTINGENCY_IMAGE_MIRROR=$mirror"
    } >> "$env_file"
    echo "CONTINGENCY_IMAGE_MIRROR=$mirror was added to $env_file"
elif [ -z "$env_file" ]; then
    echo "the images are named $mirror/...: put CONTINGENCY_IMAGE_MIRROR=$mirror in the settings file"
fi
echo "LOADED release $release from the bundle"
