# E5-05: Network exposure and the host firewall template

**Epic:** E5 (Hardening and packaging)
**Size:** M
**Depends on:** E5-02
**Hypotheses covered:** P5

## Context

Which ports the appliance exposes decides most of its attack surface. By design it exposes three: mail (25) to the internet, webmail (80) to the client's web terminator only, and the admin interface (8080) to the internal network only. Everything else stays inside the private Docker network.

Two traps make it easy to **believe** this is true without it being so:

1. **Docker publishes ports by writing its own firewall rules**, which are applied **before** the host's ordinary firewall rules in many setups. A rule that says "block port 80 from everyone except the terminator" in the host's firewall tool may have **no effect** on a published container port. The result is a service exposed to the world while the firewall configuration looks correct.
2. **Port bindings** such as "all addresses" expose a service on every network interface of the host, including ones the installer did not think about.

This ticket proves, from outside, which ports answer, and writes a firewall template that works **with** Docker's behavior, not against it.

## What to do

1. **List the intended exposure** as a table (port, protocol, direction, source allowed, destination, purpose, container): 
   - **Inbound:** 25 from the internet (any); 80 from the terminator's address; 8080 from the internal management network; management access to the host itself (SSH, not our concern, but listed as an assumption);
   - **Outbound:** mail on 25 to `main` and to the internet (for outgoing webmail mail and for delivery to the world); name resolution (DNS) to the host's resolver; time synchronization (host); **nothing else** in normal operation. Image pulls (the registry) are an **install and upgrade** need only, and are **not** needed with the offline bundle (E5-09).
   Check what each container actually needs by watching connection attempts during the whole suite (container-level connection log or host-level capture), and record anything unexpected (for example webmail trying to reach an outside host, or `admin` doing DNS lookups). Fix or document each.
2. **Published-port bindings.** In the production definition, each published port is bound to an **explicit address** taken from the environment file (E5-01), never to "all addresses" by default, and the validation step warns when an address is a wildcard. Verify with the container runtime's port listing.
3. **Scan from outside.** From the **outside host**, scan **all** TCP ports (and a sample of UDP) of the appliance's addresses. Only the intended ports answer, and only from the allowed sources. Repeat from a second source address that **is not** the terminator or the management network (port 80 and 8080 must not answer). Save the scan outputs.
4. **Internal ports.** Prove that the internal service ports are not reachable from outside the host or from any other machine: the mailbox server's IMAP, LMTP and authentication ports, the mail server's submission port, the signer's milter port, and the Docker socket (never over the network). From another machine, and from the host itself using the host's external address.
5. **Docker and the host firewall.** Reproduce the trap on the test host: create a host rule that blocks port 80 from a particular source using the ordinary tool, and show whether the published port still answers from that source. Record the result for the supported host. Then write the template so that it uses the **chain that Docker consults for traffic to containers** (the user-controlled chain Docker provides for this purpose), and show that the block now works.
6. **Write the firewall template** `install/firewall/`: rules for the supported host's firewall tool (provide the main one the owner chooses, and a plain description for others), as a commented file the installer adapts: the default policy, the inbound rules from the table, the rules in the container-traffic chain, the outbound policy if the client restricts outbound traffic, logging of dropped packets (limited), and a note that the installer must replace the placeholders (terminator address, management network). Provide a **test script** (`install/firewall/test-from-outside.sh`) that, run on the outside host, checks the intended pattern and prints PASS or FAIL per port.
7. **Outbound restrictions.** If the client restricts outbound traffic, list exactly what the appliance needs. Test the appliance with the outbound rules applied: `main` reachable; mail to the internet works; everything else blocked; **no function breaks** and no container hangs waiting for something blocked (webmail update checks, certificate revocation lookups, time sync inside containers: all must be absent or harmless). Record the timeouts of anything that tries and fails.
8. **IPv6.** Decide and test: either the appliance is IPv4-only (confirm Docker does not publish on IPv6, and the host's IPv6 addresses do not answer on the published ports), or IPv6 is supported (then the same tests are repeated on it, and the DNS records change). Record the decision. An accidental IPv6 exposure that bypasses the IPv4 rules is a classic.
9. **Container-to-container isolation.** Within the private network, confirm that `webmail` cannot reach the signer's or `admin`'s ports unnecessarily (record what is reachable, and whether segmenting into more than one network is worth doing; recommendation: separate the networks if it is cheap, for example `webmail` only on the network it needs to reach `imap` and `mta`). Implement the segmentation if it works without breaking the suite, or record why not.

## Acceptance criteria

- **P5 PASS:** the scan from the outside host shows exactly the intended ports and sources; every internal port is unreachable from other machines and from the host's external address.
- The trap is reproduced and its result recorded, and the template **works** (port 80 blocked from an unauthorized source **despite** the container publishing).
- The firewall test script passes against the template and fails when a rule is removed (demonstrate by removing each rule in turn).
- The list of unexpected outbound attempts is empty or each is recorded and resolved.
- The outbound-restricted run passes the suite (or the failing parts are recorded as requirements).
- The IPv6 decision is recorded and tested.
- Evidence (scan outputs, firewall rule listings) in `docs/evidence/E5-05/`.

## How to test

```
# On the outside host
nmap -p- -sT <appliance address>                    # only 25 (and 80, 8080 if the source is allowed)
nmap -sU --top-ports 50 <appliance address>
install/firewall/test-from-outside.sh <appliance address>

# On the appliance host
docker compose ps --format 'table {{.Name}}\t{{.Ports}}'
sudo ss -ltnp
sudo <firewall tool> list                          # and the container-traffic chain

# Outbound watch
sudo conntrack -E -o timestamp | grep <container network>      # or the available capture tool, during the whole suite
```

## Notes and pitfalls

- **Test from outside, not from the host itself.** A request from the host to its own published port takes a different path and can succeed when the outside request would not, and the other way round.
- A firewall rule that is correct and **not loaded after reboot** protects nothing. Test the rules after a reboot.
- A rule list copied from a document into a host where it **locks out the installer** is a real hazard. The template's notes include the safe procedure (keep a session open, use a time-limited trial of the rules, and confirm before saving).
- Do not forget the **management** exposure of the host itself (remote login). It is outside the product but inside the same risk. The installation guide states the assumption.

## Outputs

`install/firewall/` (template and test script), the exposure table, scan evidence in `docs/evidence/E5-05/`, decisions on IPv6 and segmentation, results for P5.
