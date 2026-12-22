# mta container: Postfix (Epic 1, ticket E1-04).
#
# Debian base pinned by tag to the release decided in docs/FINDINGS.md
# (Debian 13 "Trixie").
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        postfix \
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
COPY mta/start /usr/local/bin/mta-start
RUN chmod +x /usr/local/bin/apply-settings /usr/local/bin/healthcheck /usr/local/bin/mta-start

# Container-ready Postfix startup (technical.md E1-04: Postfix runs in the
# foreground as the container's main process; Postfix 3.3+ start-fg keeps
# master(8) in the foreground). Postfix logs to stdout via maillog_file
# (Postfix 3.4+ postlog unix-dgram service, already present in master.cf).
RUN postconf -e "maillog_file = /dev/stdout"

# The image's copy of the configuration folder, loaded into /etc/postfix at
# each start (mta/start; ticket E5-03: read-only root file system).
RUN mkdir -p /usr/local/share/contingency \
    && cp -a /etc/postfix /usr/local/share/contingency/postfix

EXPOSE 25

CMD ["/usr/local/bin/mta-start"]
