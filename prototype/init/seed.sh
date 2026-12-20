#!/bin/sh
# Seed the shared volumes on first start (Epic 4, ticket E4-08).
#
# The mta, imap and dkim services read their generated files from the shared
# `config` volume and the signing keys from the `dkim-keys` volume, the volumes
# the admin service writes (technical.md section 6). Until the admin service
# renders the initial configuration at start-up, this one-shot step fills the
# empty volumes with the prototype's generated files and fixture keys, so the
# stack starts with a working configuration. A volume that already has content
# is left alone (the admin service owns it from then on).
#
# Mounts: /seed/generated (prototype/config/generated), /seed/keys
# (prototype/keys), /data/config and /data/dkim-keys (the volumes).

set -eu

ADMIN_UID=9999
ADMIN_GID=9999

if [ ! -e /data/config/generated ]; then
    echo "seed: generated files -> config volume"
    cp -R /seed/generated /data/config/generated
    chown -R "$ADMIN_UID:$ADMIN_GID" /data/config
    # The admin service's modes: group-only for the user database (password
    # hashes), readable by all for the other generated files.
    find /data/config/generated -type d -exec chmod 755 {} +
    find /data/config/generated -type f -exec chmod 644 {} +
    chmod 640 /data/config/generated/dovecot/users
else
    echo "seed: config volume already has generated files, left alone"
fi

if [ -z "$(ls -A /data/dkim-keys)" ]; then
    echo "seed: fixture keys -> dkim-keys volume"
    for dir in /seed/keys/*/; do
        domain="$(basename "$dir")"
        key="$dir$domain.key"
        # Only the per-domain key folders (<domain>/<domain>.key).
        [ -f "$key" ] || continue
        mkdir -p "/data/dkim-keys/$domain"
        cp "$key" "/data/dkim-keys/$domain/$domain.key"
        printf 'v=DKIM1; k=rsa; p=%s\n' \
            "$(openssl pkey -in "$key" -pubout -outform DER | base64 -w0)" \
            > "/data/dkim-keys/$domain/$domain.txt"
    done
    chown -R "$ADMIN_UID:$ADMIN_GID" /data/dkim-keys
    find /data/dkim-keys -mindepth 1 -type d -exec chmod 750 {} +
    find /data/dkim-keys -name '*.key' -exec chmod 640 {} +
    find /data/dkim-keys -name '*.txt' -exec chmod 644 {} +
else
    echo "seed: dkim-keys volume already has keys, left alone"
fi

# The state files of the fixture (ticket E5-01, prototype/config/state): they
# describe the generated files seeded above (the start-up reconcile repairs any
# small difference), so the stack starts
# as a consistent installation with an administrator, the way the scenario
# suite expects. Optional mount: without /seed/state the admin service starts
# in first-run mode (setup code).
if [ -d /seed/state ] && [ ! -e /data/config/settings.toml ]; then
    echo "seed: fixture state files -> config volume"
    cp /seed/state/settings.example.toml /data/config/settings.toml
    cp /seed/state/mail.example.toml /data/config/mail.toml
    chown "$ADMIN_UID:$ADMIN_GID" /data/config/settings.toml /data/config/mail.toml
    chmod 600 /data/config/settings.toml /data/config/mail.toml
fi
