#!/bin/sh
# sbom-scan.sh (ticket E5-03, step 12): the bill of materials and the
# vulnerability scan of the release images.
#
#   sh release/sbom-scan.sh OUT_DIR IMAGE...
#
# For each image: OUT_DIR/<name>.spdx.json (SPDX, from Syft) and
# OUT_DIR/<name>.vulns.txt (Grype, every finding), OUT_DIR/<name>.fixable.txt
# (only the findings with a fix available), plus
# OUT_DIR/summary.txt (counts by severity). The scan is REPORT-ONLY unless
# SCAN_BLOCKING is set to a severity (high or critical): then the script
# exits 1 when an image has a finding of that severity or above that has a
# fix available. The owner decides whether a finding blocks a release (open
# decision of the epic); the default is report-only.
#
# The tools run as pinned containers and need the Docker socket to read the
# local images.
set -eu
SYFT="anchore/syft:v1.58.0@sha256:1be4f32a53fdf0e20751603b88a26853044648089a017cc5cad7f5778a9fda03"
GRYPE="anchore/grype:v0.124.0@sha256:4a04a5aa499cf7b31034a7a64adc098d642ab35b76535db878503dfacf8e9a77"

out=$1
shift
mkdir -p "$out"
: > "$out/summary.txt"
blocked=0
for image in "$@"; do
    name=$(echo "$image" | sed 's#.*/##; s#[:@].*##')
    docker run --rm -v /var/run/docker.sock:/var/run/docker.sock "$SYFT" \
        "docker:$image" -o spdx-json -q > "$out/$name.spdx.json"
    docker run --rm -v /var/run/docker.sock:/var/run/docker.sock \
        -v contingency-grype-db:/root/.cache/grype "$GRYPE" \
        "docker:$image" -o table -q > "$out/$name.vulns.txt" 2>/dev/null || true
    docker run --rm -v /var/run/docker.sock:/var/run/docker.sock \
        -v contingency-grype-db:/root/.cache/grype "$GRYPE" \
        "docker:$image" --only-fixed -o table -q > "$out/$name.fixable.txt" 2>/dev/null || true
    counts=""
    for sev in Critical High Medium Low Negligible Unknown; do
        n=$(grep -c " $sev " "$out/$name.vulns.txt" || true)
        counts="$counts $sev=$n"
    done
    fixable=$(grep -c " High \| Critical " "$out/$name.fixable.txt" || true)
    packages=$(grep -o '"SPDXRef-Package-[^"]*"' "$out/$name.spdx.json" | sort -u | wc -l | tr -d ' ')
    echo "$name:$counts packages=$packages high-or-critical-with-fix=$fixable" | tee -a "$out/summary.txt"
    case "${SCAN_BLOCKING:-}" in
        high|critical)
            if [ "$fixable" -gt 0 ]; then
                echo "BLOCKED: $name has $fixable high or critical findings with a fix (SCAN_BLOCKING=$SCAN_BLOCKING)"
                blocked=1
            fi ;;
        "") ;;
        *) echo "sbom-scan: SCAN_BLOCKING must be empty, high or critical" >&2; exit 2 ;;
    esac
done
[ -z "${SCAN_BLOCKING:-}" ] && echo "report-only (SCAN_BLOCKING is not set)"
exit "$blocked"
