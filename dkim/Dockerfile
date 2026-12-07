# dkim container: dkimpy-milter (Epic 2, ticket E2-01).
#
# Debian base pinned by tag to the release decided in docs/FINDINGS.md
# (Debian 13 "Trixie") - the same pinned base as the mta and imap images.
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        dkimpy-milter \
        bash \
        iproute2 \
        procps \
        rsyslog \
    && rm -rf /var/lib/apt/lists/*

# Placeholder milter configuration (no signing domains yet; E2-02/E2-03 will
# replace it) and the tiny log-forwarder configuration, both from the prototype
# config tree that compose mounts read-only into the container.
COPY prototype/config/generated/dkim/dkimpy-milter.conf /config/generated/dkim/dkimpy-milter.conf
COPY prototype/config/dkim/rsyslog.conf /etc/rsyslog.conf

COPY dkim/entrypoint.sh /usr/local/bin/dkim-entrypoint
COPY dkim/dkim-list /usr/local/bin/dkim-list
RUN chmod +x /usr/local/bin/dkim-entrypoint /usr/local/bin/dkim-list

# Runtime directory for the milter pid file (created by the milter if absent).
RUN mkdir -p /run/dkimpy-milter

EXPOSE 8892

ENTRYPOINT ["/usr/local/bin/dkim-entrypoint"]
