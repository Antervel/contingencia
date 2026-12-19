#!/bin/sh
# Helpers for the scenarios that drive the admin interface (Epic 4, ticket
# E4-15). They use the published interface (127.0.0.1:18080 in the prototype
# stack) with curl and a cookie jar, as a browser would, and always check the
# real result in the mail system, never only the page.

# The published address of the interface (18080 in the prototype stack, 8080
# in the release stack), as compose reports it.
ADMIN_URL="${ADMIN_URL:-http://$($COMPOSE port admin 8080 2>/dev/null | head -n 1)}"
ADMIN_PASSWORD="${ADMIN_PASSWORD:-scenario-admin-pass-1}"
ADMIN_JAR="$TESTS_TMP/admin-jar.txt"
ADMIN_PAGE="$TESTS_TMP/admin-page.html"

# Set the administrator's password (the recovery command of the service).
admin_reset_password() {
    printf '%s\n' "$ADMIN_PASSWORD" | $COMPOSE exec -T admin admin set-admin-password >/dev/null 2>&1
}

# The value of the hidden csrf field of the page in $ADMIN_PAGE.
admin_page_token() {
    sed -n 's/.*name="csrf" value="\([0-9a-f]*\)".*/\1/p' "$ADMIN_PAGE" | head -n 1
}

# GET a page into $ADMIN_PAGE; prints the status code.
admin_get() {
    curl -s -b "$ADMIN_JAR" -c "$ADMIN_JAR" -o "$ADMIN_PAGE" -w '%{http_code}' "$ADMIN_URL$1"
}

# Log in (a fresh jar); prints the status code of the login (303 = success).
admin_login() {
    rm -f "$ADMIN_JAR"
    admin_get /login >/dev/null
    token=$(admin_page_token)
    curl -s -b "$ADMIN_JAR" -c "$ADMIN_JAR" -o /dev/null -w '%{http_code}' \
        --data-urlencode "csrf=$token" --data-urlencode "password=$ADMIN_PASSWORD" "$ADMIN_URL/login"
}

# The session token (from the start page).
admin_token() {
    admin_get / >/dev/null
    admin_page_token
}

# POST a form with the session token: admin_form <path> name=value ...; the
# page goes to $ADMIN_PAGE; prints the status code.
admin_form() {
    path="$1"
    shift
    token=$(admin_token)
    set -- "csrf=$token" "$@"
    data=""
    for field in "$@"; do
        data="$data --data-urlencode $(printf '%s' "$field" | sed "s/'/'\\\\''/g; s/^/'/; s/\$/'/")"
    done
    eval "curl -s -b \"\$ADMIN_JAR\" -c \"\$ADMIN_JAR\" -o \"\$ADMIN_PAGE\" -w '%{http_code}' $data \"\$ADMIN_URL\$path\""
}

# Confirm the pending change and print the result text.
admin_confirm() {
    admin_form /confirm >/dev/null
    admin_result
}

# The result text of the last apply (the result page).
admin_result() {
    admin_get /result >/dev/null
    sed -n 's/.*<span class="label">\(Done\|Error\):<\/span>\(.*\)/\1: \2/p' "$ADMIN_PAGE" | head -n 1
}

# Whether the page in $ADMIN_PAGE contains a text.
admin_page_has() {
    grep -q -- "$1" "$ADMIN_PAGE"
}
