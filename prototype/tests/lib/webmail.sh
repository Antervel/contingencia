#!/bin/sh
# Webmail (Roundcube behind the SSL terminator) scripted-HTTP helpers (E3-11).
#
# Drives the webmail through the test SSL terminator (https://localhost:8443)
# using curl with a cookie jar and the Roundcube request token. Used by the
# scripted scenarios for precise checks (headers, tokens, limits, errors) and by
# the browser flows for full-page behavior (prototype/tests/e2e/).
#
# Requires: curl, a running stack (terminator + webmail healthy), RC_USER/RC_PASS.

WEB="${WEB:-https://localhost:8443}"
JAR="${JAR:-/tmp/opencode/webmail-jar.txt}"
TOKEN=""
CID=""

web_login() { # $1 = user, $2 = password; sets TOKEN
    rm -f "$JAR"
    TOKEN=$(curl -sk -c "$JAR" "$WEB/" | grep -o '_token" value="[^"]*"' | head -1 | sed 's/.*value="//;s/"//')
    curl -sk -o /dev/null -w 'LOGIN_HTTP=%{http_code}\n' -b "$JAR" -c "$JAR" -X POST "$WEB/?_task=login&_token=${TOKEN}&_action=login" \
        --data-urlencode "_user=$1" --data-urlencode "_pass=$2" --data-urlencode "_token=${TOKEN}" --data-urlencode "_task=login"
    TOKEN=$(curl -sk -b "$JAR" -c "$JAR" "$WEB/?_task=mail&_token=$TOKEN" | grep -o '_token" value="[^"]*"' | head -1 | sed 's/.*value="//;s/"//')
}

web_compose_id() { # create a new compose session; sets CID
    redir=$(curl -sk -b "$JAR" -c "$JAR" -o /dev/null -w '%{redirect_url}' "$WEB/?_task=mail&_action=compose&_token=$TOKEN")
    CID="${redir##*_id=}"
    CID="${CID%%&*}"
    CID="${CID%%\?*}"
    CID="${CID%%#*}"
}

web_send() { # <from> <to> <subject> <message> [extra fields...]
    from="$1"; to="$2"; subj="$3"; body="$4"
    shift 4
    : > /tmp/opencode/webmail-last-request.txt
    {
        echo "_token=$TOKEN"
        echo "_task=mail"
        echo "_action=send"
        echo "_id=$CID"
        echo "_from=$from"
        echo "_to=$to"
        echo "_subject=$subj"
        echo "_message=$body"
        for e in "$@"; do echo "$e"; done
    } > /tmp/opencode/webmail-last-request.txt
    curl -sk -b "$JAR" -c "$JAR" -o /tmp/opencode/webmail-send-response.html -w 'SEND_HTTP=%{http_code}\n' \
        -X POST "$WEB/?_task=mail&_action=send&_id=${CID}&_token=${TOKEN}" \
        --data-urlencode "_token=${TOKEN}" \
        --data-urlencode "_task=mail" \
        --data-urlencode "_action=send" \
        --data-urlencode "_id=${CID}" \
        --data-urlencode "_from=${from}" \
        --data-urlencode "_to=${to}" \
        --data-urlencode "_subject=${subj}" \
        --data-urlencode "_message=${body}" "$@"
}

web_send_report() { # print a concise error/success summary of the last response
    echo "--- SEND RESPONSE ---"
    grep -o -i -E "Message sent successfully|display_message|sent_successfully|SEND_FAILED|sendingfailed|no sender|emailformaterror|toomanyrecipients|senttooquickly|not authorized|not allowed|failed|Invalid|invalid|rate|denied|rejected|error|success" /tmp/opencode/webmail-send-response.html | sort -u | head -25
}
