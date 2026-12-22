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
        openssl \
    && rm -rf /var/lib/apt/lists/*

# The tiny log-forwarder configuration. The milter configuration and tables
# are not in the image: they come from the shared config volume mounted at
# /config (rendered by the admin service). Nothing may be put under /config
# here, or Docker copies it into the empty volume on first mount.
COPY prototype/config/dkim/rsyslog.conf /etc/rsyslog.conf

COPY dkim/entrypoint.sh /usr/local/bin/dkim-entrypoint
COPY dkim/dkim-list /usr/local/bin/dkim-list
# Key generator for the admin service (Epic 4, ticket E4-08, part B).
COPY dkim/dkim-gen /usr/local/bin/dkim-gen
COPY dkim/healthcheck /usr/local/bin/healthcheck
RUN chmod +x /usr/local/bin/dkim-entrypoint /usr/local/bin/dkim-list /usr/local/bin/dkim-gen /usr/local/bin/healthcheck

# Runtime directory for the milter pid file (created by the milter if absent).
RUN mkdir -p /run/dkimpy-milter

# The keys volume is written by the admin service (uid/gid 9999) with the
# private keys group-readable only; the milter user joins that group to read
# them (technical.md section 6: the readers share a group ID).
RUN groupadd --system --gid 9999 contingency \
    && usermod -aG contingency dkimpy-milter

EXPOSE 8892

ENTRYPOINT ["/usr/local/bin/dkim-entrypoint"]
