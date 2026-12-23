#!/bin/bash
# renewal-inner.sh (ticket E5-04, steps 5 and 6): the parts of the renewal
# test that run in the E5-04 test client (host network, the repository at
# /src, the Docker socket). Called by renewal.sh, one phase at a time:
#
#   renewal-inner.sh certs | install CERTNAME | renew | invalid | expiry-before | expiry-after
#
# Settings: E504_ENV (the settings file of the test stack), E504_OUT (the
# work folder). Prints Markdown; exit code = unexpected results.
set -u
env=${E504_ENV:?}
out=${E504_OUT:?}
case "$out" in /*) certs=$out/certs ;; *) certs=$(pwd)/$out/certs ;; esac
target=127.0.0.1:2525
name=backup.client.test
mailpit=http://127.0.0.1:8025
hook="sh install/tls/reload-hook.sh --env $env"
bad=0
check() { # what expected got
    local m=PASS; [ "$2" = "$3" ] || { m=FAIL; bad=$((bad + 1)); }
    echo "- $m $1: expected $2, got $3"
}
served_fp() {
    openssl s_client -starttls smtp -connect "$target" -servername "$name" </dev/null 2>/dev/null |
        openssl x509 -noout -fingerprint -sha256 2>/dev/null | sed 's/^.*=//'
}
file_fp() { openssl x509 -noout -fingerprint -sha256 -in "$1" | sed 's/^.*=//'; }
mailpit_count() { # subject prefix
    curl -s "$mailpit/api/v1/search?query=subject:%22$1%22&limit=1" | sed -n 's/.*"messages_count":\([0-9]*\).*/\1/p'
}

case "$1" in
certs)
    rm -rf "$certs"; mkdir -p "$certs/ca/new"; cd "$certs" || exit 1
    openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 3 \
        -subj "/CN=Contingency E5-04 test CA" 2>/dev/null
    : > ca/index.txt; echo 01 > ca/serial
    cat > ca.cnf <<EOF
[ca]
default_ca = test
[test]
dir = $certs/ca
database = \$dir/index.txt
new_certs_dir = \$dir/new
serial = \$dir/serial
default_md = sha256
policy = any
copy_extensions = copy
unique_subject = no
[any]
commonName = supplied
EOF
    issue() { # name host start end
        openssl req -newkey rsa:2048 -nodes -keyout "$1.key" -out "$1.csr" -subj "/CN=$2" 2>/dev/null
        printf 'subjectAltName=DNS:%s\n' "$2" > "$1.ext"
        openssl ca -batch -config ca.cnf -cert ca.pem -keyfile ca.key -in "$1.csr" -out "$1.crt" \
            -startdate "$3" -enddate "$4" -extfile "$1.ext" -notext 2>/dev/null
        cat "$1.crt" ca.pem > "$1.pem"    # the full chain: certificate, then the authority
        chmod 600 "$1.key"
    }
    now=$(date -u +%s)
    d() { date -u -d "@$(( now + $1 ))" +%Y%m%d%H%M%SZ; }
    issue a "$name" "$(d -3600)" "$(d 86400)"
    issue b "$name" "$(d -3600)" "$(d 172800)"
    issue short "$name" "$(d -3600)" "$(d "${E504_SHORT_SECONDS:-240}")"
    issue expired "$name" "$(d -7200)" "$(d -3600)"
    issue othername other.client.test "$(d -3600)" "$(d 86400)"
    # The authority of main's test certificate (main-tls.sh) is the same CA.
    issue main main "$(d -3600)" "$(d 86400)"
    issue main-expired main "$(d -7200)" "$(d -3600)"
    ls "$certs"/*.pem | sed 's|.*/||' | tr '\n' ' '; echo
    ;;
install)
    $hook "$certs/$2.pem" "$certs/$2.key"
    ;;
renew)
    echo "### Renewal under continuous traffic"
    echo
    curl -s -X DELETE "$mailpit/api/v1/messages" >/dev/null
    before=$(served_fp)
    check "port 25 serves certificate a before" "$(file_fp "$certs/a.pem")" "$before"
    stop=$out/traffic.stop; rm -f "$stop" "$out/traffic.log"
    (
        i=0
        while [ ! -e "$stop" ]; do
            i=$((i + 1))
            swaks --server "$target" --tls --ehlo mx.sender.test --from sender@sender.test \
                --to alice@client.test --h-Subject "renewal-$i" --body "message $i $(date -u +%T.%N)" \
                > "$out/traffic-$i.log" 2>&1
            rc=$?
            echo "$i $rc $(date -u +%T.%N)" >> "$out/traffic.log"
            [ $rc -eq 0 ] && rm -f "$out/traffic-$i.log"
            sleep 0.3
        done
    ) &
    loop=$!
    # A session that is open across the reload: TLS, then a slow DATA.
    (
        sleep 1; printf 'EHLO mx.sender.test\n'; sleep 1
        printf 'MAIL FROM:<sender@sender.test>\n'; sleep 1
        printf 'RCPT TO:<alice@client.test>\n'; sleep 1
        printf 'DATA\n'; sleep 1
        printf 'Subject: renewal-long-session\n\nopened before the reload\n'; sleep 10
        printf 'closed after the reload\n.\n'; sleep 2
        printf 'QUIT\n'; sleep 1
    ) | openssl s_client -starttls smtp -crlf -quiet -connect "$target" -servername "$name" \
        > "$out/long-session.log" 2>&1 &
    long=$!
    sleep 4
    echo '```'
    echo "\$ install/tls/reload-hook.sh --env ... b.pem b.key   ($(date -u +%T))"
    $hook "$certs/b.pem" "$certs/b.key"; rc=$?
    echo "(exit $rc)"
    echo '```'
    check "the hook installs b" 0 "$rc"
    sleep 8
    touch "$stop"; wait "$loop"; wait "$long"
    sent=$(wc -l < "$out/traffic.log")
    failed=$(awk '$2 != 0' "$out/traffic.log" | wc -l)
    first=$(head -n 1 "$out/traffic.log" | cut -d' ' -f3); last=$(tail -n 1 "$out/traffic.log" | cut -d' ' -f3)
    echo
    echo "Traffic: $sent messages over TLS from $first to $last (UTC), one every ~0.5 s."
    check "messages refused or failed during the replacement" 0 "$failed"
    if grep -q '250 2.0.0 Ok: queued' "$out/long-session.log"; then got=queued; else got="not queued"; fi
    check "the TLS session open across the reload completes" queued "$got"
    after=$(served_fp)
    check "port 25 serves certificate b after" "$(file_fp "$certs/b.pem")" "$after"
    n=0
    for _ in $(seq 1 40); do
        n=$(mailpit_count renewal-)
        [ "${n:-0}" -ge $((sent + 1)) ] && break
        sleep 1
    done
    check "messages delivered to main (traffic + the long session)" "$((sent + 1))" "${n:-0}"
    ;;
invalid)
    echo "### Invalid replacements (the hook must refuse; b stays served)"
    echo
    for c in "wrong key:b.pem:a.key" "expired:expired.pem:expired.key" "wrong name:othername.pem:othername.key"; do
        label=${c%%:*}; rest=${c#*:}; crt=${rest%%:*}; key=${rest#*:}
        echo '```'
        echo "\$ install/tls/reload-hook.sh --env ... $crt $key"
        $hook "$certs/$crt" "$certs/$key"; rc=$?
        echo "(exit $rc)"
        echo '```'
        check "the hook refuses: $label" 1 "$rc"
        check "port 25 still serves b after: $label" "$(file_fp "$certs/b.pem")" "$(served_fp)"
    done
    ;;
expiry-before)
    echo "### Expiry: before"
    echo
    check "port 25 serves the short-lived certificate" "$(file_fp "$certs/short.pem")" "$(served_fp)"
    echo '```'
    sh install/tls/check-cert.sh --env "$env"; rc=$?
    echo "(exit $rc)"
    echo '```'
    check "the expiry check warns before expiry" 1 "$rc"
    ;;
expiry-after)
    echo "### Expiry: after"
    echo
    echo '```'
    sh install/tls/check-cert.sh --env "$env"; rc=$?
    echo "(exit $rc)"
    echo '```'
    check "the expiry check is critical after expiry" 2 "$rc"
    swaks --server "$target" --tls --ehlo mx.sender.test --from sender@sender.test --to alice@client.test \
        --h-Subject "expired-opportunistic" > "$out/expired-send.log" 2>&1 && got=accepted || got=refused
    check "an opportunistic sender (no verification) still delivers" accepted "$got"
    v=$(openssl s_client -starttls smtp -connect "$target" -servername "$name" -CAfile "$certs/ca.pem" \
        -verify_return_error </dev/null 2>&1 | grep -m1 -o -E 'certificate has expired|Verify return code: [0-9]+ \([^)]*\)')
    check "a sender that verifies refuses it" "certificate has expired" "${v:-none}"
    echo '```'
    echo "\$ install/tls/reload-hook.sh --env ... short.pem short.key   (the expired one again)"
    $hook "$certs/short.pem" "$certs/short.key"; rc=$?
    echo "(exit $rc)"
    echo '```'
    check "the hook refuses the expired certificate" 1 "$rc"
    ;;
*)
    echo "unknown phase $1" >&2; exit 2 ;;
esac
exit "$bad"
