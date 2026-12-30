#!/bin/sh
# make-release.sh (ticket E5-09): make the files of a release from images
# that are ALREADY built, tested and published (a release never rebuilds).
# Run from the repository at the release's commit. docs/RELEASE.md.
#
#   sh release/make-release.sh --version X.Y.Z --ref REF --out DIR [options]
#
#   --version X.Y.Z        the release version (docs/RELEASE.md: the scheme)
#   --ref REF              the tag the four images were published under (CI:
#                          the full commit hash)
#   --source REPO          where they were published (default
#                          ghcr.io/antervel/contingencia)
#   --commit SHA           the commit (default: git rev-parse HEAD)
#   --webmail REF@DIGEST   the upstream webmail image (default: the one pinned
#                          in compose.release.yaml)
#   --upgrade-from-min V   the oldest release this one can be installed over
#                          (default: release/UPGRADE-FROM)
#   --notes FILE           the release notes (default: an empty template)
#   --out DIR              where to write (created; must not exist)
#   --no-bundle            skip the offline bundle
#   --sbom                 run release/sbom-scan.sh on the release's images
#   --source-map A=B, --insecure-source, --network NET
#                          tests: read the source under another name (as
#                          make-bundle.sh)
#
# Writes into DIR:
#   contingency-X.Y.Z/                  the kit: install/, compose.release.yaml
#                                       (every image pinned by digest),
#                                       webmail/, docs/, RELEASE-NOTES.md,
#                                       release-manifest.txt
#   contingency-X.Y.Z-kit.tar.gz        the kit as one file
#   contingency-X.Y.Z.bundle (+.sha256) the offline bundle (make-bundle.sh)
#   release-manifest.txt                the description of the release
#   sbom/                               bills of materials and scan (--sbom)
#   SHA256SUMS                          every file above
# Needs: docker, git, network access to the source registries.
#
# Exit status: 0 written; 1 failed; 2 usage.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=install/lib/common.sh
. "$repo/install/lib/common.sh"
CRANE_IMAGE=gcr.io/go-containerregistry/crane@sha256:e78770b31258a3846f878036d9c1f63fbe4c871f9f56990bf77fd95c013e3c1b
PLATFORM=linux/amd64

version=""; ref=""; source=ghcr.io/antervel/contingencia; commit=""; webmail=""
min=""; notes=""; out=""; bundle=1; sbom=0; maps=""; insecure=""; net=""
usage() { sed -n '2,40p' "$0" | sed 's/^# \{0,1\}//'; }
while [ $# -gt 0 ]; do
    case "$1" in
        --version) version=${2:?}; shift 2 ;;
        --ref) ref=${2:?}; shift 2 ;;
        --source) source=${2:?}; shift 2 ;;
        --commit) commit=${2:?}; shift 2 ;;
        --webmail) webmail=${2:?}; shift 2 ;;
        --upgrade-from-min) min=${2:?}; shift 2 ;;
        --notes) notes=${2:?}; shift 2 ;;
        --out) out=${2:?}; shift 2 ;;
        --no-bundle) bundle=0; shift ;;
        --sbom) sbom=1; shift ;;
        --source-map) maps="$maps ${2:?}"; shift 2 ;;
        --insecure-source) insecure=--insecure-source; shift ;;
        --network) net=${2:?}; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done
{ [ -n "$version" ] && [ -n "$ref" ] && [ -n "$out" ]; } || { usage >&2; exit 2; }
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || { echo "--version: X.Y.Z (docs/RELEASE.md)" >&2; exit 2; }
[ ! -e "$out" ] || { echo "$out exists: give a new folder" >&2; exit 2; }
[ -n "$commit" ] || commit=$(git -C "$repo" rev-parse HEAD)
[ -n "$min" ] || min=$(sed -n 's/^\([0-9][0-9.]*\).*/\1/p' "$repo/release/UPGRADE-FROM" | head -n 1)
[ -n "$webmail" ] || webmail=$(sed -n 's/^ *image: *\(roundcube\/roundcubemail@sha256:[0-9a-f]*\).*/\1/p' "$repo/compose.release.yaml")
case "$webmail" in */*/*@sha256:*) ;; *@sha256:*) webmail=docker.io/$webmail ;; *) echo "--webmail must be pinned by digest" >&2; exit 2 ;; esac
die() { echo "FAILED: $*" >&2; exit 1; }

map() { # REF -> the name to read it under
    r=$1
    for m in $maps; do
        from=${m%%=*}; to=${m#*=}
        case "$r" in "$from"/*) r="$to/${r#"$from"/}" ;; esac
    done
    echo "$r"
}
cred=""
cfg=${DOCKER_CONFIG:-$HOME/.docker}
[ ! -r "$cfg/config.json" ] || cred="-v $cfg/config.json:/creds/config.json:ro -e DOCKER_CONFIG=/creds"
crane() { # shellcheck disable=SC2086
    docker run --rm ${net:+--network "$net"} $cred --entrypoint /ko-app/crane "$CRANE_IMAGE" "$@"
}
cinsecure=""; [ -z "$insecure" ] || cinsecure=--insecure

# ---- 1. the digests (the platform's image, not a multi-platform index) --------
echo "== the images ($PLATFORM)"
digests=""
for i in admin dkim imap mta; do
    # shellcheck disable=SC2086
    d=$(crane digest $cinsecure --platform "$PLATFORM" "$(map "$source/$i:$ref")") || die "$source/$i:$ref is not published"
    echo "  $i $d"
    digests="$digests $i=$source/$i@$d"
done
wname=${webmail%@*}
# shellcheck disable=SC2086
wd=$(crane digest --platform "$PLATFORM" "$webmail") || die "cannot read $webmail"
echo "  webmail $wd (index ${webmail##*@})"
digests="$digests webmail=$wname@$wd"
ref_of() { for p in $digests; do case "$p" in "$1="*) echo "${p#*=}" ;; esac; done; }

# ---- 2. what the images are: schema, upstream versions --------------------------
local_ref() { # the image, pulled here (under its own name: the map is crane's)
    r=$(ref_of "$1")
    docker image inspect "$r" >/dev/null 2>&1 || docker pull -q "$r" >/dev/null || die "cannot pull $r"
    echo "$r"
}
schema=$(docker run --rm --entrypoint /usr/local/bin/admin "$(local_ref admin)" schema-version) || die "the admin image does not tell its schema version"
postfix=$(docker run --rm --entrypoint postconf "$(local_ref mta)" -h mail_version 2>/dev/null) || postfix=unknown
dovecot=$(docker run --rm --entrypoint dovecot "$(local_ref imap)" --version 2>/dev/null | cut -d' ' -f1) || dovecot=unknown
roundcube=$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.version"}}' "$(local_ref webmail)" 2>/dev/null) || roundcube=unknown

# ---- 3. the kit ----------------------------------------------------------------
kit=$out/contingency-$version
mkdir -p "$kit/docs"
(cd "$repo" && tar -cf - --exclude=install/tests --exclude=install/test.env install webmail) | (cd "$kit" && tar -xf -)
for d in "$repo"/docs/*.md; do cp "$d" "$kit/docs/"; done
if [ -n "$notes" ]; then cp "$notes" "$kit/RELEASE-NOTES.md"; else cp "$repo/release/RELEASE-NOTES.template.md" "$kit/RELEASE-NOTES.md"; fi
# compose.release.yaml with every image by digest; the registry host can be
# replaced (CONTINGENCY_IMAGE_MIRROR: the offline bundle).
render() {
    s=""
    for i in admin dkim imap mta; do
        r=$(ref_of "$i"); host=${r%%/*}; rest=${r#*/}
        s="$s;s|^\\( *image: \\)ghcr.io/antervel/contingencia/$i:.*\$|\\1\${CONTINGENCY_IMAGE_MIRROR:-$host}/$rest|"
    done
    r=$(ref_of webmail); host=${r%%/*}; rest=${r#*/}
    s="$s;s|^\\( *image: \\)roundcube/roundcubemail@sha256:[0-9a-f]*.*\$|\\1\${CONTINGENCY_IMAGE_MIRROR:-$host}/$rest|"
    {
        echo "# Release $version (commit $commit): every image pinned by its digest,"
        echo "# as listed in release-manifest.txt. Made by release/make-release.sh."
        sed "${s#;}" "$repo/compose.release.yaml"
    } > "$kit/compose.release.yaml"
}
render
# shellcheck disable=SC2016 # a literal ${...} in the file
n=$(grep -c '^ *image: \${CONTINGENCY_IMAGE_MIRROR:-[^}]*}/[^ ]*@sha256:[0-9a-f]\{64\}$' "$kit/compose.release.yaml" || true)
[ "$n" = 5 ] || die "the rendered compose.release.yaml pins $n images by digest, not 5"
! grep -Eq '^ *image:.*CONTINGENCY_TAG' "$kit/compose.release.yaml" || die "an image is still named by tag"

# ---- 4. the manifest -----------------------------------------------------------
manifest=$kit/release-manifest.txt
{
    echo "# Contingency Mail Appliance: release manifest (format: docs/RELEASE.md)."
    echo "format=1"
    echo "release=$version"
    echo "commit=$commit"
    echo "date=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "platform=$PLATFORM"
    for i in admin dkim imap mta webmail; do echo "image.$i=$(ref_of "$i")"; done
    echo "webmail_index=${webmail##*@}"
    echo "schema_version=$schema"
    echo "upgrade_from_min=${min:-$version}"
    echo "upstream.postfix=$postfix"
    echo "upstream.dovecot=$dovecot"
    echo "upstream.roundcube=$roundcube"
    echo "hosts=Ubuntu 24.04, Debian 12; Docker Engine 26.0 or later, Compose 2.24 or later (docs/SIZING.md)"
    echo "signing=off (docs/RELEASE.md)"
    echo "# The kit's files (every file of contingency-$version/ but this one):"
    (cd "$kit" && find . -type f ! -name release-manifest.txt | sed 's|^\./||' | LC_ALL=C sort | while read -r f; do
        echo "sha256.$f=$(sha256sum "$f" | cut -d' ' -f1)"; done)
} > "$manifest"
cp "$manifest" "$out/release-manifest.txt"
(cd "$out" && tar -czf "contingency-$version-kit.tar.gz" "contingency-$version")

# ---- 5. the bundle, the bills of materials -------------------------------------
if [ "$bundle" = 1 ]; then
    margs=""
    for m in $maps; do margs="$margs --source-map $m"; done
    # shellcheck disable=SC2086
    sh "$repo/install/bundle/make-bundle.sh" --manifest "$manifest" --kit "$kit" \
        --out "$out/contingency-$version.bundle" $margs $insecure ${net:+--network "$net"} || die "the bundle failed"
fi
if [ "$sbom" = 1 ]; then
    refs=""; for i in admin dkim imap mta webmail; do refs="$refs $(local_ref "$i")"; done
    # shellcheck disable=SC2086
    sh "$repo/release/sbom-scan.sh" "$out/sbom" $refs || die "the bills of materials failed"
fi

# ---- 6. the checksums ------------------------------------------------------------
(cd "$out" && find . -maxdepth 2 -type f ! -name SHA256SUMS ! -path "./contingency-$version/*" | sed 's|^\./||' \
    | LC_ALL=C sort | while read -r f; do sha256sum "$f"; done) > "$out/SHA256SUMS"
echo "RELEASE $version written to $out:"
sed 's/^[0-9a-f]* */  /' "$out/SHA256SUMS"
