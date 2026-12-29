#!/bin/sh
# shellcheck disable=SC2016
# (SC2016: single-quoted commands run on the test host.)
#
# daemon.sh (ticket E5-07, test only): what a restart of the container
# runtime's daemon does to the appliance, with the daemon's live-restore
# option off (Docker's default) and on.
#
# The test host is a Docker-in-Docker container whose daemon is an ordinary
# process (not the container's first process), so it can be stopped and
# started again while the containers it runs are watched. The appliance runs
# there from empty volumes (release definition, test overlay, the laptop's
# release images). While the daemon is stopped, port 25 is probed every
# second; after it starts again, the time to all healthy is measured.
#
#   sh prototype/tests/e5-07/daemon.sh [off|on] ...      (default: off on)
#
# Results: prototype/tests/output/e5-07/daemon-<mode>.txt.

set -u
cd "$(dirname "$0")/../../.." || exit 1
export MSYS_NO_PATHCONV=1
TAG=${CONTINGENCY_TAG:-0.0.0-local}
OUT=prototype/tests/output/e5-07
mkdir -p "$OUT"
NAME=contingency-e507-daemon
REPO=$(pwd -W 2>/dev/null || pwd)
FILES="compose.release.yaml:compose.test-overlay.yaml"
on() { docker exec -i "$NAME" sh -c "$*"; }
app() { on "cd /src && COMPOSE_FILE=$FILES docker compose --env-file /tmp/daemon.env $*"; }
now() { date +%s; }

start_daemon() { # live-restore true|false
    # The image's dind wrapper sets up the nested control groups (cgroup v2),
    # then runs the daemon.
    on "mkdir -p /etc/docker; printf '{\"live-restore\": $1, \"log-driver\": \"json-file\", \"log-opts\": {\"max-size\": \"10m\", \"max-file\": \"3\"}}' > /etc/docker/daemon.json
        (dind dockerd --host=unix:///var/run/docker.sock > /var/log/dockerd.log 2>&1 &)
        i=0; until docker info >/dev/null 2>&1 || [ \$i -gt 60 ]; do sleep 1; i=\$((i+1)); done"
}
stop_daemon() {
    on 'kill -TERM $(cat /var/run/docker.pid); i=0; while [ -f /var/run/docker.pid ] && [ $i -lt 60 ]; do sleep 1; i=$((i+1)); done'
}
probe25() { # one line: the greeting or "no answer"
    on 'python3 -c "
import socket
try:
    s = socket.create_connection((\"127.0.0.1\", 2525), timeout=3); print(s.recv(100).decode().strip()[:40]); s.close()
except Exception as e:
    print(\"no answer:\", type(e).__name__)"'
}
health() { on "docker ps -a --format '{{.Names}} {{.Status}}' | sed 's/^contingencia-release-//' | sort | tr '\n' ';'"; }

# Up to 4 minutes for the five services to be healthy. (The exit status of
# "up --wait" is not used: the one-shot config-init's exit makes it fail.)
wait_healthy() {
    i=0
    while [ $i -lt 120 ]; do
        h=$(health)
        n=$(printf '%s' "$h" | tr ';' '\n' | grep -cE '^(admin|dkim|imap|mta|webmail)-1 Up .*\(healthy\)')
        [ "$n" -eq 5 ] && return 0
        sleep 2; i=$((i + 1))
    done
    return 1
}

setup() {
    docker rm -f "$NAME" >/dev/null 2>&1
    docker run -d --privileged --name "$NAME" -e DOCKER_TLS_CERTDIR= -v "$REPO:/src" \
        --entrypoint sh contingency-e506-host:28.3.3-bundled -c 'sleep infinity' >/dev/null
    start_daemon false
    for img in admin imap dkim mta; do
        docker save "ghcr.io/antervel/contingencia/$img:$TAG" | docker exec -i "$NAME" docker load -q >/dev/null
    done
    for img in axllent/mailpit:v1.21.8 contingencia-release-dns:latest contingencia-release-verify:latest; do
        docker save "$img" | docker exec -i "$NAME" docker load -q >/dev/null
    done
    wm=$(sed -n 's/^ *image: \(roundcube\/roundcubemail@sha256:[0-9a-f]*\)/\1/p' compose.release.yaml)
    on "docker pull -q $wm >/dev/null"
    gid=$(on "stat -c %g /var/run/docker.sock" | tr -d '\r')
    { grep -v '^DOCKER_GID=' install/test.env; echo "DOCKER_GID=$gid"; echo "CONTINGENCY_TAG=$TAG"; } \
        | docker exec -i "$NAME" sh -c 'cat > /tmp/daemon.env'
    app --profile test up -d --wait >/dev/null 2>&1
    wait_healthy || { echo 'setup: the stack did not start'; app ps -a; exit 1; }
}

run_mode() { # off|on
    mode=$1
    lr=false; [ "$mode" = on ] && lr=true
    echo "=== daemon restart, live-restore $lr"
    stop_daemon
    start_daemon "$lr"
    app --profile test up -d --wait >/dev/null 2>&1
    wait_healthy || echo 'the stack did not start'
    echo "before: $(health)"
    echo "port 25 before: $(probe25)"
    t0=$(now)
    on 'kill -TERM $(cat /var/run/docker.pid)'
    sleep 2
    for _ in 1 2 3 4 5; do
        echo "daemon stopped, +$(( $(now) - t0 ))s: port 25: $(probe25); processes: $(on 'ps -o comm= | grep -cE "^(master|dovecot|python3|admin)"')"
        sleep 2
    done
    on 'i=0; while [ -f /var/run/docker.pid ] && [ $i -lt 60 ]; do sleep 1; i=$((i+1)); done'
    t1=$(now)
    start_daemon "$lr"
    wait_healthy || echo 'not all healthy after 4 minutes'
    echo "daemon started again: all up after $(( $(now) - t1 ))s"
    echo "after: $(health)"
    echo "port 25 after: $(probe25)"
}

modes=${*:-off on}
setup
for m in $modes; do
    run_mode "$m" 2>&1 | tee "$OUT/daemon-$m.txt"
done
docker rm -f "$NAME" >/dev/null 2>&1
