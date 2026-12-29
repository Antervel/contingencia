#!/usr/bin/env python3
"""Static check of the production definition (ticket E5-02, steps 5-12).

Reads the output of `docker compose ... config --format json` on standard
input and fails (exit 1) on any of:
  - a published port other than 25, 80 and 8080, or one without an address;
  - a container on the host network, privileged, or with a build section;
  - a prototype-only service, or a bind mount from the prototype folders;
  - a service without restart policy, real health check, log limits,
    memory and process limits, or stop grace period;
  - a dependency that does not wait for the healthy state;
  - an image that is not pinned (a version tag that is not `latest`, or a
    digest);
  - a volume without an explicit name;
  - (E5-03, docs/HARDENING.md) a service that does not drop all capabilities,
    adds one outside its documented set, lacks no-new-privileges, disables a
    security profile, has a writable root file system, or mounts the Docker
    socket (only admin may).
  - (E5-05, docs/NETWORK.md) a service on networks other than its own set,
    a mailbox or signing network that is not internal, or a web or admin
    network with outgoing address translation.

Usage: docker compose --env-file install/test.env -f compose.release.yaml \
           config --format json | python3 install/tests/check_compose.py
"""
import json
import re
import sys

EXPECTED_PORTS = {"mta": "25", "webmail": "80", "admin": "8080"}
PROTOTYPE_SERVICES = {"main", "dns", "verify", "config-init", "terminator", "stack-test", "sink"}
PINNED_TAG = re.compile(r"^(\d+\.\d+\.\d+([-.][0-9A-Za-z.-]+)?|[0-9a-f]{40}|e1-13-tmp-[0-9a-f]+)$")
# The capabilities each service may add back (docs/HARDENING.md, section 2).
ALLOWED_CAPS = {
    "admin": set(),
    "imap": {"CHOWN", "DAC_OVERRIDE", "SETGID", "SETUID", "SYS_CHROOT"},
    "dkim": {"CHOWN", "DAC_READ_SEARCH", "SETGID", "SETUID"},
    "mta": {"CHOWN", "DAC_OVERRIDE", "FOWNER", "SETGID", "SETUID", "SYS_CHROOT"},
    "webmail": {"CHOWN", "SETGID", "SETUID"},
}

# The networks of each service (docs/NETWORK.md, E5-05).
EXPECTED_NETWORKS = {
    "admin": {"admin"},
    "imap": {"mailbox"},
    "dkim": {"signing"},
    "mta": {"edge", "mailbox", "signing"},
    "webmail": {"web", "mailbox"},
}
INTERNAL_NETWORKS = {"mailbox", "signing"}
NO_MASQUERADE_NETWORKS = {"web", "admin"}
# The bridge names the host firewall rules refer to (install/firewall/).
BRIDGE_NAMES = {"edge": "ct-edge", "web": "ct-web", "admin": "ct-admin"}

errors = []


def err(msg):
    errors.append(msg)


def main():
    config = json.load(sys.stdin)
    services = config.get("services", {})
    published = []
    # The TLS folder (ticket E5-04): mounted read-only into mta, and nowhere else.
    tls_sources = set()
    for v in (services.get("mta") or {}).get("volumes", []):
        if v.get("target") == "/etc/contingency/tls":
            tls_sources.add(str(v.get("source", "")))
            if not v.get("read_only"):
                err("mta: the TLS folder is not mounted read-only")
    if not tls_sources:
        err("mta: the TLS folder is not mounted at /etc/contingency/tls")
    for name, svc in sorted(services.items()):
        if name in PROTOTYPE_SERVICES:
            err(f"{name}: prototype-only service in the production definition")
        if "build" in svc:
            err(f"{name}: has a build section (production uses released images)")
        if svc.get("network_mode") == "host":
            err(f"{name}: uses the host network")
        if svc.get("privileged"):
            err(f"{name}: is privileged")
        for p in svc.get("ports", []):
            published.append((name, str(p.get("target")), p.get("host_ip", ""), p.get("published")))
        if svc.get("restart") != "unless-stopped":
            err(f"{name}: restart policy is {svc.get('restart')!r}, expected 'unless-stopped'")
        hc = svc.get("healthcheck") or {}
        test = hc.get("test") or []
        if hc.get("disable") or not test or test == ["NONE"]:
            err(f"{name}: no health check")
        elif any("/dev/tcp" in t for t in test):
            err(f"{name}: health check only tests a port")
        log = svc.get("logging") or {}
        opts = log.get("options") or {}
        if log.get("driver") != "json-file" or "max-size" not in opts or "max-file" not in opts:
            err(f"{name}: no log size limit")
        if not svc.get("mem_limit"):
            err(f"{name}: no memory limit")
        elif str(svc.get("memswap_limit")) != str(svc.get("mem_limit")):
            err(f"{name}: swap is not limited (memswap_limit must equal mem_limit)")
        if not svc.get("pids_limit"):
            err(f"{name}: no process limit")
        if name in ("mta", "imap"):
            # E5-07: not left to the host (some give containers 1024).
            nofile = (svc.get("ulimits") or {}).get("nofile") or {}
            soft = nofile.get("soft", 0) if isinstance(nofile, dict) else nofile
            if int(soft or 0) < 65536:
                err(f"{name}: open-file limit below 65536 (ulimits.nofile)")
        if not svc.get("stop_grace_period"):
            err(f"{name}: no stop grace period")
        for dep, spec in (svc.get("depends_on") or {}).items():
            if spec.get("condition") != "service_healthy":
                err(f"{name}: depends on {dep} without waiting for it to be healthy")
        image = svc.get("image", "")
        if "@sha256:" in image:
            pass
        else:
            tag = image.rsplit(":", 1)[1] if ":" in image.rsplit("/", 1)[-1] else ""
            if not tag or tag == "latest" or not (PINNED_TAG.match(tag) or tag == "0.0.0-local"):
                err(f"{name}: image {image!r} is not pinned")
        caps = lambda key: {c.upper().removeprefix("CAP_") for c in svc.get(key) or []}
        if caps("cap_drop") != {"ALL"}:
            err(f"{name}: does not drop all capabilities")
        extra = caps("cap_add") - ALLOWED_CAPS.get(name, set())
        if extra:
            err(f"{name}: adds capabilities outside its documented set: {sorted(extra)}")
        secopt = svc.get("security_opt") or []
        if not any(o.replace("=", ":") in ("no-new-privileges:true", "no-new-privileges") for o in secopt):
            err(f"{name}: no-new-privileges is not set")
        if any("unconfined" in o for o in secopt):
            err(f"{name}: disables a security profile")
        if not svc.get("read_only"):
            err(f"{name}: the root file system is writable (read_only is not set)")
        for v in svc.get("volumes", []):
            src = str(v.get("source", ""))
            if "docker.sock" in str(v.get("target", "")) + src and name != "admin":
                err(f"{name}: mounts the Docker socket (only admin may)")
            if name != "mta" and (str(v.get("target", "")).startswith("/etc/contingency/tls") or src in tls_sources):
                err(f"{name}: mounts the TLS folder with the private key (only mta may)")
            if v.get("type") == "bind" and "/prototype/" in src.replace("\\", "/"):
                err(f"{name}: mounts a prototype folder ({src})")
    ports = sorted((n, t) for n, t, _, _ in published)
    if ports != sorted(EXPECTED_PORTS.items()):
        err(f"published ports are {ports}, expected exactly {sorted(EXPECTED_PORTS.items())}")
    for name, target, host_ip, pub in published:
        if not host_ip:
            err(f"{name}: port {target} is published on every address (no address configured)")
    for name, svc in sorted(services.items()):
        nets = set((svc.get("networks") or {}).keys())
        if svc.get("network_mode"):
            nets = {"mode:" + svc["network_mode"]}
        want = EXPECTED_NETWORKS.get(name)
        if want is not None and nets != want:
            err(f"{name}: is on networks {sorted(nets)}, expected {sorted(want)}")
    networks = config.get("networks") or {}
    for nname in sorted(INTERNAL_NETWORKS):
        if not (networks.get(nname) or {}).get("internal"):
            err(f"network {nname}: is not internal")
    for nname in sorted(NO_MASQUERADE_NETWORKS):
        opts = (networks.get(nname) or {}).get("driver_opts") or {}
        if str(opts.get("com.docker.network.bridge.enable_ip_masquerade", "")).lower() != "false":
            err(f"network {nname}: has outgoing address translation")
    for nname, bridge in sorted(BRIDGE_NAMES.items()):
        opts = (networks.get(nname) or {}).get("driver_opts") or {}
        if opts.get("com.docker.network.bridge.name") != bridge:
            err(f"network {nname}: the bridge is not named {bridge} (the firewall rules name it)")
    for vname, vol in sorted((config.get("volumes") or {}).items()):
        if not vol.get("name") or vol.get("name") == vname:
            err(f"volume {vname}: no explicit name")
    if errors:
        for e in errors:
            print("FAIL:", e)
        sys.exit(1)
    print(f"OK: {len(services)} services; ports {', '.join(f'{n}:{t}' for n, t in ports)}")


main()
