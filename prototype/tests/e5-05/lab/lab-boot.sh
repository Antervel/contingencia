#!/bin/sh
# The "boot" of the lab host: when /lab/firewall-at-boot exists, the appliance
# firewall rules are loaded BEFORE the Docker engine starts (what
# contingency-firewall.service does on a real host); then the engine starts
# and brings the appliance containers back (restart unless-stopped).
if [ -e /lab/firewall-at-boot ]; then
    sh /lab/firewall/contingency-firewall.sh --conf /lab/firewall.conf apply \
        > /lab/boot-firewall.log 2>&1
fi
exec dockerd-entrypoint.sh dockerd --host=unix:///var/run/docker.sock
