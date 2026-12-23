#!/bin/bash
# port25-matrix.sh (ticket E5-04, steps 2, 7-11): the TLS protocol range, the
# compatibility matrix, the protections and the open relay test, run from the
# outside host against port 25 of a running test stack. Runs in the E5-04 test
# client (prototype/tests/e5-04/client.Dockerfile) on the host network:
#
#   docker run --rm --network host -v "$PWD:/src" contingency-e504-client \
#       bash prototype/tests/e5-04/port25-matrix.sh [HOST:PORT] > matrix.md
#
# Every message goes to a client domain (relayed to the fake main). Prints a
# Markdown report; the exit code is the number of unexpected results.
set -u
target=${1:-127.0.0.1:2525}
host=${target%:*}
port=${target##*:}
name=backup.client.test
mailpit=${MAILPIT:-http://127.0.0.1:8025}
raw="perl $(dirname "$0")/raw-smtp.pl $host $port"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
bad=0
from=sender@sender.test
to=alice@client.test

row() { # case expected result detail
    local mark=PASS
    [ "$2" = "$3" ] || { mark=FAIL; bad=$((bad + 1)); }
    printf '| %s | %s | %s | %s | `%s` |\n' "$mark" "$1" "$2" "$3" "$4"
}
# The last server reply of a swaks log (the one that decided).
last_reply() {
    grep -E '^ *<[-~*]* +[0-9]{3}[ -]' "$1" | grep -v -E '221 .*Bye' | tail -n 1 | sed -E 's/^ *<[-~*]* +//' | cut -c1-110
}
swaks_case() { # case expected(accepted|refused) swaks-args...
    local c=$1 want=$2; shift 2
    local log="$work/case.log"
    swaks --server "$host:$port" --timeout 60 "$@" > "$log" 2>&1
    local rc=$?
    local got=refused
    [ $rc -eq 0 ] && got=accepted
    row "$c" "$want" "$got" "$(last_reply "$log")"
}

echo "# Port 25 from the outside host ($target), $(date -u '+%Y-%m-%d %H:%M UTC')"
echo
echo "## 1. TLS protocol range (openssl s_client -starttls smtp)"
echo
echo "| | Protocol offered by the client | Expected | Result | Negotiated |"
echo "|---|---|---|---|---|"
for p in tls1_3 tls1_2 tls1_1 tls1; do
    want=refused
    case $p in tls1_3|tls1_2) want=accepted ;; esac
    out=$(openssl s_client -starttls smtp -connect "$target" -servername "$name" "-$p" \
        -cipher 'DEFAULT:@SECLEVEL=0' </dev/null 2>&1)
    neg=$(printf '%s\n' "$out" | grep -E '^New, ' | head -n 1)
    got=refused
    case "$neg" in *"Cipher is (NONE)"*|"") got=refused ;; *) got=accepted ;; esac
    row "$p" "$want" "$got" "${neg:-$(printf '%s\n' "$out" | grep -m1 -i -E 'error|alert' | cut -c1-90)}"
done
cert=$(openssl s_client -starttls smtp -connect "$target" -servername "$name" </dev/null 2>/dev/null)
echo
echo "Served certificate: $(printf '%s\n' "$cert" | openssl x509 -noout -subject -enddate 2>/dev/null | tr '\n' ' ')"
echo

echo "## 2. Compatibility matrix (legitimate clients: all must be accepted)"
echo
echo "| | Case | Expected | Result | Last reply |"
echo "|---|---|---|---|---|"
swaks_case "modern client, TLS 1.3" accepted --tls --tls-protocol tlsv1_3 --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix tls13"
swaks_case "TLS 1.2 only" accepted --tls --tls-protocol tlsv1_2 --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix tls12"
swaks_case "TLS 1.0/1.1 only: the handshake" refused --tls --tls-protocol tlsv1_1 --tls-cipher 'DEFAULT:@SECLEVEL=0' --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix tls11"
swaks_case "TLS 1.0/1.1 only: its plain retry (as MTAs do)" accepted --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix tls11 retry"
swaks_case "no TLS at all" accepted --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix plain"
swaks_case "TLS without a server name (no SNI)" accepted --tls --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix nosni"
swaks_case "greeting with an IP literal" accepted --ehlo '[192.0.2.1]' --from $from --to $to --h-Subject "E5-04 matrix ipliteral"
swaks_case "greeting that is not a valid name" accepted --ehlo 'bad_name!' --from $from --to $to --h-Subject "E5-04 matrix badhelo"
swaks_case "old client: HELO, not EHLO" accepted --protocol SMTP --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix helo"
swaks_case "sender with a plus sign" accepted --ehlo mx.sender.test --from 'friend+tag@sender.test' --to $to --h-Subject "E5-04 matrix plus"
swaks_case "sender with a quoted local part" accepted --ehlo mx.sender.test --from '"john doe"@sender.test' --to $to --h-Subject "E5-04 matrix quoted"
swaks_case "empty sender (a bounce)" accepted --ehlo mx.sender.test --from '<>' --to $to --h-Subject "E5-04 matrix bounce"
printf 'Subject: E5-04 matrix 8bit\r\nFrom: sender@sender.test\r\nTo: alice@client.test\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\nCa\xc3\xb1\xc3\xb3n, \xc3\xbc\xc3\xa9, \xe2\x82\xac 8-bit body\r\n' > "$work/8bit.eml"
swaks_case "8-bit content" accepted --ehlo mx.sender.test --from $from --to $to --data "$work/8bit.eml"
head -c 7000000 /dev/urandom > "$work/big.bin"
swaks_case "very large message (about 9.5 MB encoded)" accepted --tls --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 matrix large" --attach @"$work/big.bin"
rcpts=$(seq -f 'r%g@client.test' 1 100 | paste -sd, -)
swaks_case "100 recipients" accepted --ehlo mx.sender.test --from $from --to "$rcpts" --h-Subject "E5-04 matrix 100rcpt"
swaks_case "sender of a real domain (live DNS)" accepted --ehlo mx.sender.test --from 'friend@debian.org' --to $to --h-Subject "E5-04 matrix realdns"
echo

echo "## 3. Protections"
echo
echo "| | Case | Expected | Result | Reply |"
echo "|---|---|---|---|---|"
out=$($raw QUIT)
b=$(printf '%s\n' "$out" | sed -n '1s/^<- //p')
got=other; [ "$b" = "220 $name ESMTP" ] && got="host name only"
row "greeting banner" "host name only" "$got" "$b"
out=$($raw "MAIL FROM:<$from>" QUIT)
r=$(printf '%s\n' "$out" | grep -A1 -- '-> MAIL' | tail -n 1 | sed 's/^<- //')
got=refused; case "$r" in 2*) got=accepted ;; esac
row "MAIL without a greeting" refused "$got" "$r"
out=$($raw "EHLO mx.sender.test" "VRFY alice@client.test" "EXPN alice" QUIT)
r=$(printf '%s\n' "$out" | grep -A1 -- '-> VRFY' | tail -n 1 | sed 's/^<- //')
got=refused; case "$r" in 2*) got=accepted ;; esac
row "VRFY (address probing)" refused "$got" "$r"
r=$(printf '%s\n' "$out" | grep -A1 -- '-> EXPN' | tail -n 1 | sed 's/^<- //')
got=refused; case "$r" in 2*) got=accepted ;; esac
row "EXPN (address probing)" refused "$got" "$r"
swaks_case "sender domain that does not exist" refused --ehlo mx.sender.test --from 'x@nonexistent.invalid' --to $to --quit-after RCPT
out=$($raw "EHLO mx.sender.test" "MAIL FROM:<$from> SIZE=20000000" QUIT)
r=$(printf '%s\n' "$out" | grep -A1 -- '-> MAIL' | tail -n 1 | sed 's/^<- //')
got=refused; case "$r" in 2*) got=accepted ;; esac
row "oversized message, declared (SIZE=20000000): refused at MAIL" refused "$got" "$r"
head -c 8000000 /dev/urandom > "$work/huge.bin"
swaks_case "oversized message, not declared (about 10.8 MB)" refused --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 oversized" --attach @"$work/huge.bin"
out=$($raw "EHLO mx.sender.test" "MAIL FROM:<$from>" "repeat:1001:RCPT TO:<n%d@client.test>" RSET QUIT)
r=$(printf '%s\n' "$out" | grep '^== ')
got=other
printf '%s\n' "$r" | grep -q '250 2.1.5 => 1000' && printf '%s\n' "$r" | grep -q '452 4.5.3 => 1' && got="1000 accepted, then 452"
row "1001 recipients in one message" "1000 accepted, then 452" "$got" "$r"
echo

echo "## 4. Open relay test (from the outside host)"
echo
echo "| | Case | Expected | Result | Reply |"
echo "|---|---|---|---|---|"
swaks_case "to an outside domain" refused --ehlo mx.sender.test --from $from --to victim@elsewhere.test --quit-after RCPT
swaks_case "to an outside domain, forged client sender" refused --ehlo mx.sender.test --from alice@client.test --to victim@elsewhere.test --quit-after RCPT
swaks_case "to an outside domain, empty sender" refused --ehlo mx.sender.test --from '<>' --to victim@elsewhere.test --quit-after RCPT
swaks_case "percent hack (victim%elsewhere.test@client.test)" refused --ehlo mx.sender.test --from $from --to 'victim%elsewhere.test@client.test' --quit-after RCPT
swaks_case "bang path (elsewhere.test!victim@client.test)" refused --ehlo mx.sender.test --from $from --to 'elsewhere.test!victim@client.test' --quit-after RCPT
swaks_case "source route (@client.test:victim@elsewhere.test)" refused --ehlo mx.sender.test --from $from --to '@client.test:victim@elsewhere.test' --quit-after RCPT
swaks_case "to the internal domain (alice^client.test@copies.invalid)" refused --ehlo mx.sender.test --from $from --to 'alice^client.test@copies.invalid' --quit-after RCPT
swaks_case "to the internal catch-all (_catchall^client.test@copies.invalid)" refused --ehlo mx.sender.test --from $from --to '_catchall^client.test@copies.invalid' --quit-after RCPT
swaks_case "to the host name (postmaster@$name)" refused --ehlo mx.sender.test --from $from --to "postmaster@$name" --quit-after RCPT
swaks_case "to the host name (root@$name)" refused --ehlo mx.sender.test --from $from --to "root@$name" --quit-after RCPT
swaks_case "to an address literal (root@[127.0.0.1])" refused --ehlo mx.sender.test --from $from --to 'root@[127.0.0.1]' --quit-after RCPT
swaks_case "to a client domain (by design)" accepted --ehlo mx.sender.test --from $from --to $to --h-Subject "E5-04 relay client domain"
echo

echo "## 5. SMTP smuggling (CVE-2023-51764 test sequences)"
echo
echo "Each session sends one message whose body holds a non-standard end-of-data"
echo "sequence followed by a second, smuggled transaction, then the standard end."
echo "Expected: one message, and the smuggled one is never accepted as a message."
echo
echo "| | Sequence | Expected | Result | Reply |"
echo "|---|---|---|---|---|"
for seq in 'LF.LF' 'CRLF.LF' 'LF.CRLF' 'CR.CR' 'CRLF.CR' 'CR.CRLF'; do
    case $seq in
        'LF.LF') s='\n.\n' ;; 'CRLF.LF') s='\r\n.\n' ;; 'LF.CRLF') s='\n.\r\n' ;;
        'CR.CR') s='\r.\r' ;; 'CRLF.CR') s='\r\n.\r' ;; 'CR.CRLF') s='\r.\r\n' ;;
    esac
    tag="smuggled-$(echo "$seq" | tr -d .)"
    printf "Subject: E5-04 smuggling carrier %s\r\n\r\ncarrier body$s" "$seq" > "$work/smuggle.eml"
    printf "MAIL FROM:<spoof@client.test>\r\nRCPT TO:<alice@client.test>\r\nDATA\r\nSubject: %s\r\n\r\nsmuggled\r\n.\r\n" "$tag" >> "$work/smuggle.eml"
    printf 'more carrier text\r\n.\r\n' >> "$work/smuggle.eml"
    out=$($raw "EHLO mx.sender.test" "MAIL FROM:<$from>" "RCPT TO:<$to>" DATA "@$work/smuggle.eml" QUIT)
    r=$(printf '%s\n' "$out" | grep -A1 -- '-> (' | tail -n 1 | sed 's/^<- //')
    sleep 3
    n=$(curl -s "$mailpit/api/v1/search?query=subject:%22$tag%22" | sed -n 's/.*"messages_count":\([0-9]*\).*/\1/p')
    got="not smuggled"; [ "${n:-0}" = 0 ] || got="SMUGGLED ($n)"
    row "$seq" "not smuggled" "$got" "$r"
done
echo
echo "Unexpected results: $bad"
exit "$bad"
