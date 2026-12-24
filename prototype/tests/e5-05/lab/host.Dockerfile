# The appliance host of the E5-05 firewall lab (test only): a Linux host with
# its own kernel firewall tables and Docker engine (Docker in Docker), so that
# the published ports, DOCKER-USER and the INPUT trap behave as on a real host.
FROM docker:28.3.3-dind
RUN apk add --no-cache socat iproute2
COPY lab-boot.sh /usr/local/bin/lab-boot.sh
ENTRYPOINT ["/bin/sh", "/usr/local/bin/lab-boot.sh"]
