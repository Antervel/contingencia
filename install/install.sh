#!/bin/sh
# install.sh (Epic 5, ticket E5-08): the guided installation of the appliance.
#
#   sudo sh install/install.sh --env .env [options]    (from the installation folder)
#
#   --env FILE        settings file (default ./.env); never written
#   --dry-run         print what each step would do; change nothing
#   --step            ask before each step (y: run it, s: skip it, q: stop)
#   --bundle BUNDLE   load the images from the release's offline bundle (the
#                     bundle file, or the folder it was unpacked into:
#                     install/bundle/load-bundle.sh) instead of pulling them;
#                     a folder of saved images with SHA256SUMS (a development
#                     bundle, E5-08) is loaded as it is
#   --no-password     no initial password: the admin service prints a one-time
#                     setup code in its log instead (the default is to use
#                     the file admin-password in the secrets folder if it
#                     exists, or else to generate a password and show it once)
#   --timeout SEC     how long to wait for the services to be healthy
#                     (default 300)
#   --main HOST, --no-outside   passed to the readiness check
#
# Steps, in order (each prints what it does):
#   1. the readiness check (preflight.sh); any FAIL stops the installation;
#   2. the volumes, with their fixed names (an existing volume is kept);
#   3. the initial administrator password (see --no-password);
#   4. the mail TLS certificate: CONTINGENCY_TLS_CERT and _KEY installed into
#      the TLS folder (install/tls/reload-hook.sh), when it is not there yet;
#   5. the images: loaded from the bundle or pulled, then checked against the
#      release's image list (images.lock: one line per image, its reference
#      and its content fingerprint, install/lib/common.sh) when there is one;
#   6. start: admin first, then the others in the production order; waits
#      for every service to be healthy, or names the one that is not and
#      prints the end of its log;
#   7. the next steps (addresses, DNS, verify-install.sh), and the generated
#      password, once.
#
# Safe to run again at any time: on an installed appliance it changes no data,
# regenerates no secret and recreates nothing that is up to date; it reports.
# After an interruption it continues where it stopped. It never removes a
# volume and never writes the settings file. It prints no secret except the
# generated initial password, once, at the end (to the terminal when there is
# one).
#
# What it changes: Docker volumes, images and containers of the appliance; the
# secrets folder (a generated admin-password file, deleted again once the
# admin service has stored the password hashed). Root is needed only to
# generate the password (the file belongs to the admin service's user).
#
# Exit code: 0 installed and healthy, 1 a step failed (the message says what
# to do; running the script again is safe), 2 wrong usage.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
env_file=./.env
dry=0
step=0
bundle=""
no_password=0
timeout=300
pre_args=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --env) env_file=${2:?--env needs a file}; shift 2 ;;
        --dry-run) dry=1; shift ;;
        --step) step=1; shift ;;
        --bundle) bundle=${2:?}; shift 2 ;;
        --no-password) no_password=1; shift ;;
        --timeout) timeout=${2:?}; shift 2 ;;
        --main) pre_args="$pre_args --main ${2:?}"; shift 2 ;;
        --no-outside) pre_args="$pre_args --no-outside"; shift ;;
        -h|--help) sed -n '2,45p' "$0"; exit 0 ;;
        *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
    esac
done
case "$timeout" in ''|*[!0-9]*) echo "--timeout takes seconds" >&2; exit 2 ;; esac
[ -r "$env_file" ] || { echo "the settings file $env_file cannot be read (see install/.env.example)" >&2; exit 2; }
env_file=$(cd "$(dirname "$env_file")" && pwd)/$(basename "$env_file")
if [ -d "$bundle" ]; then bundle=$(cd "$bundle" && pwd)
elif [ -f "$bundle" ]; then bundle=$(cd "$(dirname "$bundle")" && pwd)/$(basename "$bundle")
elif [ -n "$bundle" ]; then echo "no such bundle: $bundle" >&2; exit 2; fi

# shellcheck source=install/lib/common.sh
. "$here/lib/common.sh"
kit_init "$env_file"
HELPER=$(kit_helper_image)

fail() { echo "FAILED: $1"; echo "Fix it, then run install.sh again: it continues where it stopped."; exit 1; }
n=0
begin() { # TITLE: prints the step; returns 1 when the operator skips it
    n=$((n + 1))
    echo
    echo "=== Step $n of 7: $1"
    [ "$step" = 1 ] || return 0
    printf 'Run this step? [y]es, [s]kip, [q]uit: '
    read -r answer </dev/tty || answer=q
    case "$answer" in
        y|Y|yes|'') return 0 ;;
        s|S) echo "skipped"; return 1 ;;
        *) echo "stopped by the operator"; exit 1 ;;
    esac
}
run() { # COMMAND...: runs it, or prints it in a dry run
    if [ "$dry" = 1 ]; then echo "  would run: $*"; else "$@"; fi
}
# Whether the appliance's state exists (the administrator is set up):
# 0 yes, 1 no, 2 cannot tell (then no password is generated).
installed() {
    docker volume inspect "${PROJECT}_config" >/dev/null 2>&1 || return 1
    mp=$(docker volume inspect -f '{{.Mountpoint}}' "${PROJECT}_config" 2>/dev/null || true)
    if [ -n "$mp" ] && [ -d "$mp" ]; then
        [ -f "$mp/settings.toml" ] && return 0 || return 1
    fi
    if docker image inspect "$HELPER" >/dev/null 2>&1; then
        docker run --rm --network none --label com.docker.compose.project= --label com.docker.compose.service= \
            -v "${PROJECT}_config:/v:ro" --entrypoint test "$HELPER" -f /v/settings.toml && return 0 || return 1
    fi
    return 2
}
secrets_dir=$(env_value CONTINGENCY_SECRETS_DIR)
secrets_dir=${secrets_dir:-./secrets}
case "$secrets_dir" in /*) ;; *) secrets_dir=$KIT_DIR/${secrets_dir#./} ;; esac
pwfile=$secrets_dir/admin-password
marker=$secrets_dir/.admin-password.generated

echo "Contingency Mail Appliance: installation of release $TAG, project $PROJECT"
[ "$dry" = 1 ] && echo "(dry run: nothing is changed)"

# ---- 1. readiness ------------------------------------------------------------
if begin "readiness check (install/preflight.sh)"; then
    # shellcheck disable=SC2086 # the options, split on purpose
    if ! sh "$here/preflight.sh" --env "$env_file" ${bundle:+--bundle "$bundle"} $pre_args; then
        fail "the readiness check found a FAIL (above); nothing was installed in this run"
    fi
fi

# ---- 2. volumes --------------------------------------------------------------
if begin "volumes"; then
    for v in config dkim-keys mail queue webmail-db; do
        name=${PROJECT}_$v
        if docker volume inspect "$name" >/dev/null 2>&1; then
            echo "  $name exists: kept as it is"
        else
            # The labels Compose expects; the volume is empty, and the first
            # container that mounts it copies the image's files and owners in.
            run docker volume create --label "com.docker.compose.project=$PROJECT" \
                --label "com.docker.compose.volume=$v" "$name" | sed 's/^/  created: /'
        fi
    done
fi

# ---- 3. initial administrator password ---------------------------------------
generated=0
if begin "initial administrator password"; then
    state=0; installed || state=$?
    if [ "$state" = 0 ] && [ -f "$marker" ] && [ -f "$pwfile" ]; then
        echo "  the administrator was created from a password generated by an earlier, interrupted run: it is shown at the end"
        generated=1
    elif [ "$state" = 0 ]; then
        echo "  the administrator already exists: nothing to do (a lost password: operator guide section 11)"
    elif [ -f "$marker" ] && [ -f "$pwfile" ]; then
        echo "  a password generated by an earlier, interrupted run is in place: it is shown at the end"
        generated=1
    elif [ -f "$pwfile" ]; then
        echo "  using the provided $pwfile (delete it after the installation)"
    elif [ "$state" = 2 ] && [ "$no_password" = 0 ]; then
        fail "cannot tell whether the appliance already has an administrator (the configuration volume exists, its files cannot be read here); run as root, or use --no-password"
    elif [ "$no_password" = 1 ]; then
        echo "  none: the admin service prints a one-time setup code in its log (step 6 says where)"
    elif [ "$(id -u)" != 0 ]; then
        fail "generating the initial password needs root (the file belongs to the admin service's user, uid 9999); run with sudo, or provide $pwfile, or use --no-password"
    elif [ "$dry" = 1 ]; then
        echo "  would generate a password into $pwfile (owner uid 9999, mode 0400) and show it once at the end"
    else
        if [ ! -d "$secrets_dir" ]; then
            mkdir -p "$secrets_dir"
            chown 9999:9999 "$secrets_dir"
            chmod 700 "$secrets_dir"
        fi
        (
            umask 077
            pw=$(LC_ALL=C tr -dc 'A-HJ-NP-Za-km-z2-9' </dev/urandom | head -c 20)
            printf '%s\n' "$pw" > "$pwfile.tmp"
        )
        chown 9999:9999 "$pwfile.tmp"
        chmod 400 "$pwfile.tmp"
        : > "$marker"
        chmod 600 "$marker"
        mv "$pwfile.tmp" "$pwfile"
        echo "  generated (shown once at the end)"
        generated=1
    fi
fi

# ---- 4. the mail TLS certificate ---------------------------------------------
if begin "mail TLS certificate"; then
    tls=$(env_value CONTINGENCY_TLS_DIR)
    case "$tls" in /*) ;; *) tls=$KIT_DIR/${tls#./} ;; esac
    if [ -f "$tls/mail.pem" ]; then
        echo "  $tls/mail.pem is installed: kept (renewals: install/tls/reload-hook.sh)"
    elif [ "$dry" = 1 ]; then
        echo "  would create $tls (mode 0700) and install the certificate with install/tls/reload-hook.sh"
    else
        [ -d "$tls" ] || { mkdir -p "$tls" && chmod 700 "$tls"; } || fail "cannot create $tls"
        (cd "$KIT_DIR" && sh "$here/tls/reload-hook.sh" --env "$env_file") 2>&1 | sed 's/^/  /'
        [ -f "$tls/mail.pem" ] || fail "the certificate was not installed (above)"
    fi
fi

# ---- 5. images ---------------------------------------------------------------
if begin "images"; then
    all=1
    for ref in $(kit_images); do docker image inspect "$ref" >/dev/null 2>&1 || all=0; done
    if [ -n "$bundle" ] && [ "$all" = 1 ]; then
        echo "  every image is present: the bundle is not loaded again"
    elif [ -n "$bundle" ] && { [ -f "$bundle" ] || [ -r "$bundle/images/BUNDLE.txt" ]; }; then
        # A release bundle (E5-09): checked, then loaded by digest.
        run sh "$here/bundle/load-bundle.sh" --env "$env_file" "$bundle" || fail "the bundle was refused (above)"
    elif [ -n "$bundle" ]; then
        (cd "$bundle" && sha256sum -c --quiet SHA256SUMS) || fail "the bundle $bundle does not match its checksums; copy it again"
        for f in "$bundle"/*.tar "$bundle"/*.tar.gz; do
            [ -f "$f" ] || continue
            echo "  loading $(basename "$f")"
            run docker load -q -i "$f" >/dev/null || fail "loading $f failed"
        done
    fi
    for ref in $(kit_images); do
        if docker image inspect "$ref" >/dev/null 2>&1; then
            echo "  $ref present"
        else
            # (With a bundle: an image it does not hold, such as the webmail
            # image pinned by its registry digest, which a load does not
            # restore on every engine; the offline case is E5-09's.)
            [ -z "$bundle" ] || echo "  $ref is not in the bundle: pulling it"
            echo "  pulling $ref"
            run docker pull -q "$ref" >/dev/null || fail "pulling $ref failed; check the network and CONTINGENCY_TAG, or use --bundle"
        fi
    done
    lock=$KIT_DIR/images.lock
    if [ -r "$lock" ] && [ "$dry" = 0 ]; then
        bad=0
        while read -r ref want; do
            case "$ref" in ''|'#'*) continue ;; esac
            ref=$(printf '%s' "$ref" | sed "s/\${CONTINGENCY_TAG}/$TAG/")
            have=""; if docker image inspect "$ref" >/dev/null 2>&1; then have=$(image_fingerprint "$ref"); fi
            if [ "$have" != "$want" ]; then echo "  MISMATCH $ref: ${have:-missing}, the release lists $want"; bad=1; fi
        done < "$lock"
        [ "$bad" = 0 ] || fail "an image is not the one the release lists (images.lock): do not run it; get the images again"
        echo "  every image matches the release's list (images.lock)"
    else
        echo "  no images.lock in $KIT_DIR: the images are not compared with a release list (E5-09)"
    fi
fi

# ---- 6. start ----------------------------------------------------------------
# The health of a service: healthy, starting, unhealthy, or its state.
health() {
    id=$($COMPOSE ps -aq "$1" 2>/dev/null | head -n 1)
    [ -n "$id" ] || { echo missing; return; }
    docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$id" 2>/dev/null || echo missing
}
wait_healthy() { # SERVICES...
    t0=$(date +%s)
    while :; do
        pending=""
        for s in "$@"; do [ "$(health "$s")" = healthy ] || pending="$pending $s"; done
        [ -z "$pending" ] && return 0
        if [ $(($(date +%s) - t0)) -ge "$timeout" ]; then
            for s in $pending; do
                echo "  $s is $(health "$s") after ${timeout}s; the end of its log:"
                $COMPOSE logs --no-color --tail 30 "$s" 2>&1 | grep -v 'setup code' | sed 's/^/    | /'
            done
            fail "not every service is healthy:$pending (docs/RUNBOOKS.md section 6 lists the usual causes)"
        fi
        sleep 3
    done
}
if begin "start"; then
    if [ "$dry" = 1 ]; then
        echo "  would run: $COMPOSE up -d admin   (then wait for healthy)"
        echo "  would run: $COMPOSE up -d         (then wait for every service)"
    else
        out=$($COMPOSE up -d admin 2>&1) || { printf '%s\n' "$out" | sed 's/^/  /'; fail "starting admin failed (above)"; }
        echo "  waiting for admin to be healthy"
        wait_healthy admin
        # The rest in the production order (the definition's dependencies).
        out=$($COMPOSE up -d 2>&1) || { printf '%s\n' "$out" | sed 's/^/  /'; fail "starting the services failed (above)"; }
        echo "  waiting for every service to be healthy (up to ${timeout}s)"
        # shellcheck disable=SC2086 # the service names
        wait_healthy $SERVICES
        echo "  every service is healthy"
    fi
fi

# ---- 7. next steps -----------------------------------------------------------
begin "next steps" || exit 0
admin_bind=$(env_value CONTINGENCY_ADMIN_BIND); admin_bind=${admin_bind:-127.0.0.1:8080}
host=$(env_value CONTINGENCY_PUBLIC_HOSTNAME)
cat <<EOF
  1. The admin interface: http://$admin_bind/ (an internal address: from
     another machine, use an SSH tunnel: ssh -L 8080:$admin_bind <this host>).
EOF
if [ "$generated" = 1 ] || [ -f "$pwfile" ]; then
    # The administrator comes from an initial password, with default settings.
    echo "     Log in with the initial password, then on the Settings page set the"
    echo "     address of the main mail server (empty until then: mail waits in the"
    echo "     queue), check the DKIM selector before the first domain, and change"
    echo "     the password."
elif installed; then
    echo "     Log in with the administrator's password."
else
    echo "     The one-time setup code is in the admin log:"
    echo "       $COMPOSE logs admin | grep 'setup code'"
fi
cat <<EOF
  2. The webmail, through the client's web terminator (HTTPS), which forwards
     to $(env_value CONTINGENCY_WEBMAIL_BIND).
  3. DNS (a human task, the checklist of E5-10): the A record of $host, its
     reverse name, the MX records of each domain, and the DKIM record that
     the admin interface shows for each domain once it is added.
  4. Main: it must accept mail from this host's address (the checklist).
  5. Check the installation:
       sh install/verify-install.sh --env $env_file
EOF
if [ "$generated" = 1 ] && [ "$dry" = 0 ] && [ -f "$pwfile" ]; then
    if installed; then
        tty=/dev/stdout
        if [ -w /dev/tty ] && ( : >/dev/tty ) 2>/dev/null; then tty=/dev/tty; else
            echo "  (no terminal: the password goes to the standard output; do not keep this output)"; fi
        {
            echo
            echo "  INITIAL ADMINISTRATOR PASSWORD (shown once, never stored in clear):"
            echo "      $(cat "$pwfile")"
            echo "  Log in with it, then change it on the settings page."
        } >"$tty"
        rm -f "$pwfile" "$marker"
        echo "  The password file was deleted (the admin service stores the password hashed)."
    else
        echo "  The generated password file is kept until the admin service has stored it; run install.sh again."
    fi
fi
echo
echo "Done."
