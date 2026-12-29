#!/bin/sh
# Ticket E5-02: static check of the production definition, rendered with the
# example settings (what an installation looks like). The test overlay must be
# refused by the same check (it proves the check sees what it looks for), and
# so must each deliberate weakening of the hardening (E5-03).
#   sh install/tests/test-compose.sh
cd "$(dirname "$0")/../.." || exit 1
PYTHON=${PYTHON:-python3}
fail=0

echo "--- production definition"
if docker compose --env-file install/.env.example -f compose.release.yaml config --format json \
    | "$PYTHON" install/tests/check_compose.py; then
    echo "PASS: the production definition"
else
    echo "FAIL: the production definition"
    fail=1
fi

echo "--- with the test overlay (must be refused)"
if docker compose --env-file install/.env.example -f compose.release.yaml -f compose.test-overlay.yaml \
    config --format json | "$PYTHON" install/tests/check_compose.py >/dev/null; then
    echo "FAIL: the test overlay passed the production check"
    fail=1
else
    echo "PASS: the test overlay is refused"
fi
# Ticket E5-03: each hardening rule is enforced (one deliberate weakening per
# case, applied to the rendered definition; the check must name it).
break_case() {
    out=$(docker compose --env-file install/.env.example -f compose.release.yaml config --format json \
        | "$PYTHON" -c "import json,sys; c=json.load(sys.stdin); $2; json.dump(c,sys.stdout)" \
        | "$PYTHON" install/tests/check_compose.py)
    if echo "$out" | grep -q "$3"; then
        echo "PASS: $1 is refused"
    else
        echo "FAIL: $1 passed the check"
        fail=1
    fi
}
echo "--- hardening breaks (each must be refused)"
break_case "a writable root" "c['services']['dkim']['read_only']=False" "dkim: the root file system is writable"
break_case "an extra capability" "c['services']['webmail']['cap_add'].append('NET_ADMIN')" "webmail: adds capabilities"
break_case "keeping all capabilities" "c['services']['admin'].pop('cap_drop')" "admin: does not drop all"
break_case "new privileges" "c['services']['imap']['security_opt']=[]" "imap: no-new-privileges"
break_case "the socket in mta" "c['services']['mta']['volumes'].append({'type':'bind','source':'/var/run/docker.sock','target':'/var/run/docker.sock'})" "mta: mounts the Docker socket"
break_case "the open-file limit left to the host" "c['services']['imap'].pop('ulimits')" "imap: open-file limit below 65536"
break_case "the TLS folder in webmail (E5-04)" "c['services']['webmail']['volumes'].append({'type':'bind','source':'/etc/contingency/tls','target':'/tls','read_only':True})" "webmail: mounts the TLS folder"
break_case "a writable TLS folder (E5-04)" "[v.update(read_only=False) for v in c['services']['mta']['volumes'] if v.get('target')=='/etc/contingency/tls']" "mta: the TLS folder is not mounted read-only"
break_case "webmail on the signing network (E5-05)" "c['services']['webmail']['networks']['signing']=None" "webmail: is on networks"
break_case "admin on the mailbox network (E5-05)" "c['services']['admin']['networks']['mailbox']=None" "admin: is on networks"
break_case "a mailbox network with a route out (E5-05)" "c['networks']['mailbox']['internal']=False" "network mailbox: is not internal"
break_case "address translation on web (E5-05)" "c['networks']['web']['driver_opts'].pop('com.docker.network.bridge.enable_ip_masquerade')" "network web: has outgoing address translation"
break_case "an unnamed edge bridge (E5-05)" "c['networks']['edge'].pop('driver_opts')" "network edge: the bridge is not named"
exit $fail
