# Test client for ticket E5-04 (never part of the appliance): stands for the
# outside host (swaks, openssl s_client) and for a Linux appliance host when
# running install/tls/reload-hook.sh (openssl, the Docker command line).
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates openssl swaks libnet-ssleay-perl libio-socket-ssl-perl \
        libauthen-sasl-perl docker-cli procps curl \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
