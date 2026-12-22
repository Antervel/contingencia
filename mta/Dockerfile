# mta container: Postfix (Epic 1, ticket E1-04).
#
# Debian base pinned by tag to the release decided in docs/FINDINGS.md
# (Debian 13 "Trixie").
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        postfix \
        dnsutils \
    && rm -rf /var/lib/apt/lists/*

COPY prototype/config/postfix/main.cf /etc/postfix/main.cf
COPY prototype/config/postfix/master.cf /etc/postfix/master.cf
# Static recipient access map used by scenario 07 (E1-05). Static files live in
# the image: /config is the shared volume the admin service renders into.
COPY prototype/config/postfix/recipient_access /etc/postfix/recipient_access
# The settings the admin service renders (generated/postfix/settings.cf) are
# applied at start and before each reload by this fixed helper (Epic 4, E4-11).
COPY mta/healthcheck /usr/local/bin/healthcheck
COPY mta/apply-settings /usr/local/bin/apply-settings
RUN chmod +x /usr/local/bin/apply-settings /usr/local/bin/healthcheck

# Container-ready Postfix startup (technical.md E1-04: Postfix runs in the
# foreground as the container's main process; Postfix 3.3+ start-fg keeps
# master(8) in the foreground). Postfix logs to stdout via maillog_file
# (Postfix 3.4+ postlog unix-dgram service, already present in master.cf).
RUN postconf -e "maillog_file = /dev/stdout"

EXPOSE 25

CMD ["/bin/sh", "-c", "/usr/local/bin/apply-settings && exec /usr/sbin/postfix start-fg"]
