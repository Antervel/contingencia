# verify container: test-only independent DKIM verifiers (Epic 2, ticket E2-04).
#
# Debian base pinned by tag to the release decided in docs/FINDINGS.md (Debian 13
# "Trixie"), same as the mta and imap images. Runs the independent DKIM verifiers
# used by the prototype harness: the dkimpy library (verifier 1, same author as the
# signer, baseline) and the OpenDKIM tools (verifier 2, different implementation).
# Profile "test" in compose.yaml: not started by default.

FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        python3-dkim \
        python3-dnspython \
        opendkim-tools \
        dnsutils \
    && rm -rf /var/lib/apt/lists/*

COPY verify/ /verify/
RUN chmod +x /verify/use-test-dns

# Test-only container driven by the DKIM harness through
# `docker compose --profile test exec -T verify ...` (see prototype/tests/lib/dkim.sh).
# It first points its resolver at the test `dns` service (verify/use-test-dns).
CMD ["/verify/use-test-dns"]
