# dns container: test-only DNS service for the DKIM experiments (Epic 2, ticket E2-04).
#
# Debian base pinned by tag to the release decided in docs/FINDINGS.md (Debian 13
# "Trixie"), same as the mta and imap images. Runs dnsmasq in the foreground
# (-k) answering TXT records (_domainkey.<domain>) for the fixture signing
# domains. Profile "test" in compose.yaml: not started by default.

FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        dnsmasq \
        dnsutils \
    && rm -rf /var/lib/apt/lists/*

COPY prototype/dns/dkim.conf /etc/dnsmasq.d/dkim.conf

EXPOSE 53

ENTRYPOINT ["/usr/sbin/dnsmasq"]
CMD ["-k", "--conf-file=/etc/dnsmasq.d/dkim.conf", "--no-resolv"]
