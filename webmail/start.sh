#!/bin/sh
# Webmail start (ticket E5-03): replaces the Roundcube image's entrypoint in
# the production definition, so the root file system can be read-only.
#
# The image's entrypoint copies Roundcube into /var/www/html, rewrites it at
# every start (installto.sh, composer install) and generates the configuration
# into it. None of that is needed here: Roundcube is served from the image's
# read-only copy (webmail/apache-site.conf), the image is pinned, and the
# configuration is the read-only file config.inc.php plus the files in
# /var/roundcube/config. This script only:
#   1. makes the session encryption key of this start (memory only; a restart
#      signs the users out);
#   2. creates or updates the database schema (as www-data; an existing
#      database file created by the old entrypoint, root and world-writable,
#      is given to www-data and made private);
#   3. creates the temporary folder and starts Apache in the foreground.
set -eu
cd /usr/src/roundcubemail

umask 027
mkdir -p /run/roundcube
head -c 24 /dev/urandom | base64 | head -c 24 > /run/roundcube/des_key
chgrp www-data /run/roundcube /run/roundcube/des_key
chmod 0750 /run/roundcube
chmod 0640 /run/roundcube/des_key

db=/var/roundcube/db/sqlite.db
chown www-data:www-data /var/roundcube/db
if [ -f "$db" ]; then
    # Give the file to www-data first (a file left by the image's own
    # entrypoint is root-owned), then make it private AS its owner: root has
    # no FOWNER here, so it may not change the mode of a file it does not own.
    chown www-data:www-data "$db"
    setpriv --reuid=www-data --regid=www-data --init-groups chmod 0600 "$db"
fi
setpriv --reuid=www-data --regid=www-data --init-groups \
    bin/initdb.sh --dir="$PWD/SQL" --update \
    || echo "webmail start: the database could not be initialized or updated" >&2

mkdir -p /tmp/roundcube-temp
chown www-data:www-data /tmp/roundcube-temp

exec apache2-foreground
