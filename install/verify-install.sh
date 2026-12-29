#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run inside containers.)
#
# verify-install.sh (Epic 5, ticket E5-08): proves, after an installation,
# that the appliance works. It changes nothing the client cares about: it
# creates and deletes no domain, mailbox or setting, and uses the production
# definition only (no test service). Optionally, and only when asked, it
# sends two test messages (the smoke test).
#
#   sh install/verify-install.sh --env .env [options]   (from the installation folder)
#
#   --env FILE             settings file (default ./.env)
#   --url URL              the real webmail address (https://...), through the
#                          client's web terminator: redirect, cookie flags and
#                          forwarded protocol are checked there
#   --backup-dir DIR       where backups are written (informational)
#   --report FILE          also write the report to FILE (for the handover)
#   Smoke test (off unless --smoke-mailbox is given; the installer chooses a
#   test domain and mailbox and creates them first: this script creates
#   nothing):
#   --smoke-mailbox ADDR      a mailbox of the appliance: a message is sent to
#                             it on port 25 and must arrive in it
#   --smoke-password-file F   the file holding that mailbox's password (one
#                             line; needed to log in to the webmail)
#   --smoke-send-to ADDR      after logging in to the webmail as the mailbox,
#                             send a message to ADDR (check that it arrives)
#
# Checks: the five services healthy; the hardening audit (which also lists
# the published ports against the settings); the certificate on port 25 (name,
# validity, the installed one, the chain); the webmail and admin answer; the
# monitoring check's conditions (install/check.sh); each enabled domain's DKIM
# key exists and matches the DNS record the admin interface shows; backups.
#
# Exit code: 0 the installation works (warnings may be printed), 1 a check
# failed, 2 wrong usage. Prints no secret.
set -u

here=$(cd "$(dirname "$0")" && pwd)
env_file=./.env
url=""
backup_dir=""
report=""
smoke_mailbox=""
smoke_pwfile=""
smoke_to=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?}; shift 2 ;;
        --url) url=${2%/}; shift 2 ;;
        --backup-dir) backup_dir=${2:?}; shift 2 ;;
        --report) report=${2:?}; shift 2 ;;
        --smoke-mailbox) smoke_mailbox=${2:?}; shift 2 ;;
        --smoke-password-file) smoke_pwfile=${2:?}; shift 2 ;;
        --smoke-send-to) smoke_to=${2:?}; shift 2 ;;
        -h|--help) sed -n '4,37p' "$0"; exit 0 ;;
        *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
    esac
done
[ -r "$env_file" ] || { echo "the settings file $env_file cannot be read" >&2; exit 2; }
if [ -n "$smoke_to" ] && [ -z "$smoke_pwfile" ]; then echo "--smoke-send-to needs --smoke-password-file" >&2; exit 2; fi
# shellcheck source=install/lib/common.sh
. "$here/lib/common.sh"
kit_init "$env_file"
HELPER="ghcr.io/antervel/contingencia/imap:$TAG"

main() {
echo "Installation check of the Contingency Mail Appliance"
echo "  date:     $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "  host:     $(uname -n), $(sed -n 's/^PRETTY_NAME=//p' /etc/os-release 2>/dev/null | tr -d '"')"
echo "  runtime:  Docker $(docker version -f '{{.Server.Version}}' 2>/dev/null), Compose $(docker compose version --short 2>/dev/null)"
echo "  release:  $TAG, project $PROJECT"
echo "  images:"
for ref in $(kit_images); do
    if docker image inspect "$ref" >/dev/null 2>&1; then echo "    $ref fingerprint $(image_fingerprint "$ref")"; else echo "    $ref MISSING"; fi
done

echo "== Services"
for s in $SERVICES; do
    id=$($COMPOSE ps -aq "$s" 2>/dev/null | head -n 1)
    st=$( [ -n "$id" ] && docker inspect -f '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{end}}' "$id" 2>/dev/null)
    case "$st" in
        "running healthy") say PASS "$s: running and healthy" ;;
        "") say FAIL "$s: does not exist" "sh install/install.sh --env $env_file" ;;
        *) say FAIL "$s: ${st% }" "docker compose -f compose.release.yaml logs --tail 50 $s; docs/RUNBOOKS.md section 6" ;;
    esac
done
out=$(sh "$here/audit-hardening.sh" --project "$PROJECT" --env "$env_file" 2>&1); rc=$?
if [ "$rc" = 0 ]; then
    say PASS "hardening audit: $(printf '%s\n' "$out" | tail -n 1) (rules, published ports and addresses)"
else
    printf '%s\n' "$out" | grep '^FAIL' | while IFS= read -r l; do say FAIL "audit: ${l#FAIL }"; done
    KIT_FAIL=$((KIT_FAIL + 1))
    say INFO "hardening audit: $rc rule(s) broken (sh install/audit-hardening.sh --env $env_file)"
fi

echo "== Mail port and certificate"
out=$(cd "$KIT_DIR" && sh "$here/tls/check-cert.sh" --env "$env_file" --days 21 --crit-days 7 2>&1); rc=$?
case "$rc" in
    0) say PASS "certificate: $(printf '%s\n' "$out" | paste -sd '|' - | sed 's/|/; /g')" ;;
    1) say WARN "certificate: $(printf '%s\n' "$out" | paste -sd '|' - | sed 's/|/; /g')" ;;
    *) say FAIL "certificate: $(printf '%s\n' "$out" | paste -sd '|' - | sed 's/|/; /g')" "docs/MAIL-TLS.md" ;;
esac
smtp=$(env_value CONTINGENCY_SMTP_BIND)
host=$(env_value CONTINGENCY_PUBLIC_HOSTNAME)
chain=$(openssl s_client -starttls smtp -connect "$smtp" -servername "$host" -showcerts 2>/dev/null </dev/null | grep -c 'BEGIN CERTIFICATE')
if [ "$chain" -ge 2 ]; then say PASS "port 25 ($smtp): STARTTLS with the full chain ($chain certificates)"
elif [ "$chain" = 1 ]; then say WARN "port 25 ($smtp): STARTTLS with the certificate only, no chain" "the TLS folder must hold the full chain (install/tls/reload-hook.sh)"
else say FAIL "port 25 ($smtp): no TLS handshake" "docker compose -f compose.release.yaml logs --tail 50 mta"; fi

echo "== Web"
admin_bind=$(env_value CONTINGENCY_ADMIN_BIND); admin_bind=${admin_bind:-127.0.0.1:8080}
if curl -fsS --max-time 10 "http://$admin_bind/healthz" >/dev/null 2>&1; then say PASS "admin: answers on $admin_bind, its state is valid"
else say FAIL "admin: http://$admin_bind/healthz does not answer" "the admin log; an invalid state file: operator guide section 11"; fi
wm=$(env_value CONTINGENCY_WEBMAIL_BIND)
code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 10 "http://$wm/" 2>/dev/null)
case "$code" in
    200) say PASS "webmail: answers on $wm" ;;
    *) say FAIL "webmail: http://$wm/ answered ${code:-nothing}" "docker compose -f compose.release.yaml logs --tail 50 webmail" ;;
esac
if [ -n "$url" ]; then
    hdr=$(curl -sS -D - -o "${TMPDIR:-/tmp}/verify-webmail.$$" --max-time 15 "$url/" 2>&1); rc=$?
    body=$(cat "${TMPDIR:-/tmp}/verify-webmail.$$" 2>/dev/null); rm -f "${TMPDIR:-/tmp}/verify-webmail.$$"
    if [ "$rc" != 0 ] || ! printf '%s' "$hdr" | grep -q '^HTTP/[0-9.]* 200'; then
        say FAIL "webmail at $url: no page ($(printf '%s' "$hdr" | head -n 1 | tr -d '\r'))" "the web terminator's configuration (docs/WEBMAIL-CONFIG.md)"
    else
        say PASS "webmail at $url: the login page"
        ck=$(printf '%s' "$hdr" | grep -i '^set-cookie:' | head -n 1)
        case "$ck" in
            '') say WARN "webmail at $url: no session cookie on the login page" ;;
            *) if printf '%s' "$ck" | grep -qi 'secure' && printf '%s' "$ck" | grep -qi 'httponly'; then say PASS "webmail at $url: the session cookie is Secure and HttpOnly"
               else say FAIL "webmail at $url: the session cookie lacks Secure or HttpOnly" "the terminator must send X-Forwarded-Proto: https (docs/WEBMAIL-CONFIG.md)"; fi ;;
        esac
        h=${url#https://}; h=${h%%/*}
        if printf '%s' "$body" | grep -q "http://$h"; then say FAIL "webmail at $url: the page links to http://$h" "the terminator must send X-Forwarded-Proto: https"
        else say PASS "webmail at $url: no plain-HTTP links (the forwarded protocol is honored)"; fi
        loc=$(curl -sS -o /dev/null -w '%{http_code} %{redirect_url}' --max-time 10 "http://$h/" 2>/dev/null)
        case "$loc" in
            30[1278]\ https://*) say PASS "webmail: http://$h/ redirects to HTTPS" ;;
            *) say WARN "webmail: http://$h/ does not redirect to HTTPS (${loc:-no answer})" "redirect plain HTTP at the terminator" ;;
        esac
    fi
else
    say INFO "webmail through the terminator: not checked (give --url https://...)"
fi

echo "== Appliance conditions (install/check.sh)"
out=$(cd "$KIT_DIR" && sh "$here/check.sh" --env "$env_file" ${backup_dir:+--backup-dir "$backup_dir"} 2>&1); rc=$?
case "$rc" in
    0) say PASS "check: $out" ;;
    1) say WARN "check: $out" "docs/RUNBOOKS.md section 6" ;;
    *) say FAIL "check: $out" "docs/RUNBOOKS.md section 6" ;;
esac

echo "== Signing keys"
keys=$(docker run --rm --network none --user 0:0 --label com.docker.compose.project= --label com.docker.compose.service= \
    -v "${PROJECT}_config:/c:ro" -v "${PROJECT}_dkim-keys:/k:ro" --entrypoint sh "$HELPER" -c '
    awk "/^\[\[domains\]\]/ { d = \"\" } /^domain = / { gsub(/\"/, \"\", \$3); d = \$3 } /^enabled = true/ && d != \"\" { print d }" /c/mail.toml |
    while read -r d; do
        key=/k/$d/$d.key; rec=/c/dns-output/$d.txt
        if [ ! -f "$key" ]; then echo "missing $d"; continue; fi
        [ -f "$rec" ] || { echo "norecord $d"; continue; }
        # (Keys written before E5-08 have a blank line after the PEM header,
        # which OpenSSL 3 refuses: it is skipped.)
        have=$(grep -v "^[[:space:]]*\$" "$key" | openssl pkey -pubout -outform DER 2>/dev/null | base64 | tr -d "\n")
        want=$(sed -n "s/.*p=\([A-Za-z0-9+\/=]*\).*/\1/p" "$rec" | head -n 1)
        if [ -n "$have" ] && [ "$have" = "$want" ]; then echo "ok $d"; else echo "differs $d"; fi
    done' 2>&1)
if [ -z "$keys" ]; then say WARN "signing keys: no enabled domain (add one in the admin interface)"; fi
printf '%s\n' "$keys" | while read -r r d; do
    case "$r" in
        ok) say PASS "signing key: $d, matches the record the admin interface shows" ;;
        missing) say FAIL "signing key: $d has no key" "create it on the domain's page; publish its record" ;;
        norecord) say FAIL "signing key: $d has no DNS record text" "re-apply on the Status page" ;;
        differs) say FAIL "signing key: $d does not match its DNS record text" "re-apply on the Status page; then compare with the published record" ;;
        '') ;;
        *) say UNKNOWN "signing keys: $r $d" ;;
    esac
done | tee "${TMPDIR:-/tmp}/verify-keys.$$"
KIT_FAIL=$((KIT_FAIL + $(grep -c '^FAIL' "${TMPDIR:-/tmp}/verify-keys.$$")))
KIT_PASS=$((KIT_PASS + $(grep -c '^PASS' "${TMPDIR:-/tmp}/verify-keys.$$")))
KIT_WARN=$((KIT_WARN + $(grep -c '^UNKNOWN' "${TMPDIR:-/tmp}/verify-keys.$$")))
rm -f "${TMPDIR:-/tmp}/verify-keys.$$"

echo "== Backups"
if [ -n "$backup_dir" ]; then
    newest=$(find "$backup_dir" -maxdepth 2 -name MANIFEST -path '*contingency-backup-*' 2>/dev/null | sort | tail -n 1)
    if [ -n "$newest" ]; then say INFO "backup: newest $(sed -n 's/^created=//p' "$newest") ($newest)"
    else say INFO "backup: none yet in $backup_dir (docs/RUNBOOKS.md section 1)"; fi
else
    say INFO "backup: not checked (give --backup-dir)"
fi

if [ -n "$smoke_mailbox" ]; then smoke; else
    echo "== Smoke test"; say INFO "smoke test: not run (it needs --smoke-mailbox; see --help)"; fi

echo "== Result: $KIT_PASS passed, $KIT_WARN warning(s), $KIT_FAIL failure(s)"
if [ "$KIT_FAIL" -gt 0 ]; then echo "NOT WORKING: fix every FAIL above, then run this check again."; return 1; fi
echo "THE INSTALLATION WORKS"
}

# The smoke test: a message to the mailbox on port 25, seen in the mailbox;
# then, logged in to the webmail as the mailbox, a message to --smoke-send-to.
smoke() {
    echo "== Smoke test (asked for: it sends test messages)"
    token="verify-install-$(date +%s)-$$"
    msg="${TMPDIR:-/tmp}/verify-msg.$$"
    printf 'From: <%s>\r\nTo: <%s>\r\nSubject: %s\r\nDate: %s\r\nMessage-ID: <%s@verify-install>\r\n\r\nA test message from install/verify-install.sh. It can be deleted.\r\n' \
        "$smoke_mailbox" "$smoke_mailbox" "$token" "$(date -R)" "$token" > "$msg"
    if curl -sS --max-time 30 --ssl --insecure "smtp://$smtp" --mail-from "$smoke_mailbox" --mail-rcpt "$smoke_mailbox" -T "$msg" >/dev/null 2>&1; then
        say PASS "smoke: port 25 accepted a message for $smoke_mailbox"
        i=0; found=0
        while [ $i -lt 30 ]; do
            if $COMPOSE exec -T imap doveadm search -u "$smoke_mailbox" mailbox INBOX header Subject "$token" 2>/dev/null | grep -q .; then found=1; break; fi
            sleep 2; i=$((i + 1))
        done
        if [ "$found" = 1 ]; then say PASS "smoke: the message is in the mailbox of $smoke_mailbox"
        else say FAIL "smoke: the message did not reach the mailbox within 60 s" "docker compose -f compose.release.yaml logs --tail 50 mta imap"; fi
    else
        say FAIL "smoke: port 25 refused the message for $smoke_mailbox" "is the domain added and enabled? docker compose ... logs mta"
    fi
    rm -f "$msg"
    [ -n "$smoke_pwfile" ] || { say INFO "smoke: webmail not tested (no --smoke-password-file)"; return; }
    [ -r "$smoke_pwfile" ] || { say FAIL "smoke: $smoke_pwfile cannot be read"; return; }
    web=${url:-http://$wm}
    jar="${TMPDIR:-/tmp}/verify-jar.$$"
    t=$(curl -sk -c "$jar" "$web/" | grep -o '_token" value="[^"]*"' | head -n 1 | sed 's/.*value="//; s/"//')
    # The password goes to curl from a file, never on its command line.
    pwenc="${TMPDIR:-/tmp}/verify-pw.$$"
    (umask 077; printf '_pass=' > "$pwenc"; head -n 1 "$smoke_pwfile" | tr -d '\r\n' | od -An -tx1 | tr -d ' \n' | sed 's/\(..\)/%\1/g' >> "$pwenc")
    curl -sk -o /dev/null -b "$jar" -c "$jar" -X POST "$web/?_task=login&_action=login" \
        --data-urlencode "_user=$smoke_mailbox" --data "@$pwenc" --data-urlencode "_token=$t" --data "_task=login" --data "_action=login"
    rm -f "$pwenc"
    page=$(curl -sk -b "$jar" -c "$jar" "$web/?_task=mail")
    t=$(printf '%s' "$page" | grep -o '"request_token":"[^"]*"' | head -n 1 | sed 's/.*:"//; s/"//')
    if [ -z "$t" ]; then
        say FAIL "smoke: the webmail login as $smoke_mailbox failed" "check the password file; the webmail log"
        rm -f "$jar"; return
    fi
    say PASS "smoke: logged in to the webmail as $smoke_mailbox"
    if [ -z "$smoke_to" ]; then rm -f "$jar"; say INFO "smoke: no message sent from the webmail (no --smoke-send-to)"; return; fi
    redir=$(curl -sk -b "$jar" -c "$jar" -o /dev/null -w '%{redirect_url}' "$web/?_task=mail&_action=compose&_token=$t")
    cid=${redir##*_id=}; cid=${cid%%&*}
    resp=$(curl -sk -b "$jar" -c "$jar" -X POST "$web/?_task=mail&_unlock=loading&_lang=en_US&_framed=1" \
        --data-urlencode "_token=$t" --data "_task=mail" --data "_action=send" --data-urlencode "_id=$cid" \
        --data-urlencode "_from=$smoke_mailbox" --data-urlencode "_to=$smoke_to" \
        --data-urlencode "_subject=$token (webmail)" --data-urlencode "_message=A test message from install/verify-install.sh, sent through the webmail.")
    rm -f "$jar"
    if printf '%s' "$resp" | grep -q 'sent_successfully\|messagesent'; then
        say PASS "smoke: the webmail sent a message to $smoke_to (subject \"$token (webmail)\"): check that it arrives"
    else
        say FAIL "smoke: the webmail did not send the message to $smoke_to" "the webmail and mta logs"
    fi
}

if [ -n "$report" ]; then
    main | tee "$report"
    rc=$(tail -n 1 "$report" | grep -q 'THE INSTALLATION WORKS' && echo 0 || echo 1)
    chmod 600 "$report" 2>/dev/null
    exit "$rc"
fi
main
