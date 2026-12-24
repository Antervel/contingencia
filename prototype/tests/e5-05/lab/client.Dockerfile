# The outside machines of the E5-05 firewall lab (test only): a scanner and
# simple listeners that stand for "the internet".
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        nmap netcat-openbsd socat iproute2 curl ca-certificates swaks \
    && rm -rf /var/lib/apt/lists/*
