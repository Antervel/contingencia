#!/bin/sh
# Shared helper library for the DKIM harness (ticket E2-04).
# Extends the scenario helpers with DKIM-specific operations on saved messages.

TESTS_LIB_DIR="${TESTS_LIB_DIR:-$(cd "$(dirname "$0")" && pwd)}"
SCRIPT_DIR="$TESTS_LIB_DIR"
REPO_ROOT=$(cd "$SCRIPT_DIR/../../.." && pwd)

# Provides $COMPOSE (from COMPOSE_FILE, default compose.yaml) and ensure_services().
TESTS_LIB_DIR="$TESTS_LIB_DIR"
. "$TESTS_LIB_DIR/stack.sh"

DKIM_PROFILE="${DKIM_PROFILE:-test}"
DKIM_SERVICE="${DKIM_SERVICE:-verify}"

dkim_verify() {
    # dkim_verify <file> : run both independent verifiers on a raw message.
    # Reads the file from stdin (works for host paths), prints one line per
    # verifier (PASS/FAIL plus the verifier's own words) plus a summary.
    # Returns non-zero if either verifier fails.
    cat "$1" | $COMPOSE --profile "$DKIM_PROFILE" exec -T -i "$DKIM_SERVICE" \
        python3 /verify/verify_msg.py -
}

dkim_signature_info() {
    # dkim_signature_info <file> : print the DKIM-Signature tags in readable form.
    python3 "$TESTS_LIB_DIR/dkim_siginfo.py" "$1"
}

dkim_count_signatures() {
    # dkim_count_signatures <file> : print how many DKIM-Signature headers exist.
    python3 "$TESTS_LIB_DIR/dkim_count.py" "$1"
}

# Allow direct invocation: prototype/tests/lib/dkim.sh verify <file>
if [ "$#" -gt 0 ]; then
    case "$1" in
        verify)
            shift
            dkim_verify "$@"
            ;;
        signature-info)
            shift
            dkim_signature_info "$@"
            ;;
        count-signatures)
            shift
            dkim_count_signatures "$@"
            ;;
        *)
            echo "unknown command: $1" >&2
            exit 2
            ;;
    esac
fi
