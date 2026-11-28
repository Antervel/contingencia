#!/bin/sh
# sender-check.sh <message.eml> [queue_id]
#
# Four-value sender check for the sender-identity tickets (E3-06, W6; reused by the
# E3-11 scenarios). Prints, for one saved message:
#   From header         - the From: header value found in the message file
#   Envelope sender     - the envelope sender (Return-Path, falling back to the Postfix
#                         queue-manager "from=<...>" line when a queue id is given)
#   DKIM d=             - the d= tag of the DKIM-Signature header (empty when unsigned)
#   Postfix log sender  - the envelope sender Postfix logged for this message's queue id
#
# Usage:
#   sender-check.sh evidence/E3-06/attempt.eml <queue-id>

SCRIPT_DIR="${TESTS_LIB_DIR:-$(cd "$(dirname "$0")" && pwd)}"
. "$SCRIPT_DIR/stack.sh"

FILE="${1:-}"
QUEUE_ID="${2:-}"

if [ -z "$FILE" ] || [ ! -f "$FILE" ]; then
    echo "usage: $0 <message.eml> [queue_id]" >&2
    exit 2
fi

FROM=$(grep -i -m1 '^From:' "$FILE" | sed -e 's/^[Ff][Rr][Oo][Mm]:[[:space:]]*//' -e 's/^[[:space:]]*//' -e 's/[<>]//g')

ENV_SENDER=$(grep -i -m1 '^Return-Path:' "$FILE" | sed -e 's/^[Rr][Ee][Tt][Uu][Rr][Nn]-[Pp][Aa][Tt][Hh]:[[:space:]]*//' -e 's/^[[:space:]]*//' -e 's/[<>]//g')

DKIM_D=$(python3 "$SCRIPT_DIR/dkim_siginfo.py" "$FILE" 2>/dev/null | grep -i -m1 '^ *[dD]=' | sed -e 's/^ *[dD]=//' -e 's/;//')

POSTFIX_FROM=""
if [ -n "$QUEUE_ID" ]; then
    POSTFIX_FROM=$(docker compose -f "$COMPOSE_FILE" logs mta 2>/dev/null \
        | grep -i "${QUEUE_ID}" 2>/dev/null \
        | grep -oiE 'from=<[^>]*>' | head -n1 | sed -e 's/from=<//' -e 's/>//')
fi

echo "From header       : ${FROM:-<none>}"
echo "Envelope sender   : ${ENV_SENDER:-<none>}"
echo "DKIM d=           : ${DKIM_D:-<unsigned>}"
echo "Postfix log sender: ${POSTFIX_FROM:-<unknown>}"
