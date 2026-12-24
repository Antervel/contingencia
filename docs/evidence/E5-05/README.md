# E5-05 evidence: network exposure and the host firewall

Laptop (Docker Desktop 28.3.3), images `0.0.0-local`, 2026-12-24. Design and
decisions: `docs/NETWORK.md`; template: `install/firewall/`; summary:
`docs/FINDINGS-E5.md`, section E5-05.

**The firewall lab** (`prototype/tests/e5-05/lab.sh`, `lab/compose.lab.yaml`)
stands in for the test host. The "appliance host" is a Linux machine of its
own: a Docker-in-Docker container with its own kernel firewall tables and
Docker engine (28.3.3, iptables-nft). It runs the production definition with
the ports bound to its address, 203.0.113.10. Outside machines on the same
network have known source addresses:

- 203.0.113.5: the management network (203.0.113.0/29);
- 203.0.113.20: the web terminator;
- 203.0.113.99: a stranger;
- 203.0.113.40: "the internet" (listeners on 25, 80, 443, 53).

Port 22 on the lab host is a stand-in listener for the host's remote login.

| File | What it shows | Made by |
|---|---|---|
| `lab/baseline.txt` | Published ports and listening sockets; with no rules, webmail and admin answer every source | `lab.sh baseline` |
| `lab/trap.txt` | The trap: an INPUT rule against the stranger on the webmail port has no effect (counter 0); the same rule in DOCKER-USER blocks | `lab.sh trap` |
| `lab/template.txt` | The template's rules, loaded; the full TCP scan (`nmap -p-`) from each source shows exactly the intended ports; a UDP sample (top 50) shows none | `lab.sh template` |
| `lab/breaks.txt` | Each rule removed in turn (with and without the catch-all drop): which removals the outside and outbound probes detect | `lab.sh breaks` |
| `lab/internal.txt` | The internal ports from the host's own external address, and from a stranger with a route to the container networks (with a positive control), with and without the template | `lab.sh internal` |
| `lab/ipv6.txt` | Nothing answers on the host's IPv6 address | `lab.sh ipv6` |
| `lab/reboot.txt` | Reboot without the boot unit (rules gone, webmail and admin exposed); reboot with the rules loaded before the engine (all scans pass) | `lab.sh reboot` |
| `lab/outbound.txt` | With `RESTRICT_OUTBOUND=yes`: what each container can still open towards "the internet" | `lab.sh outbound` |
| `suite.txt` | The whole scenario suite on the segmented networks (production definition + test overlay) | `prototype/tests/run-all.sh` |
| `suite-restricted.txt` | The same suite with the template's outbound rules loaded in Docker Desktop's VM, watched by the connection tracker | `outbound-watch.sh` + `run-all.sh` |
| `watch/report.txt` | Every new connection seen during the restricted run, by source and destination | `outbound-watch.sh report` |
| `watch/rules-after.txt` | The rule counters after the restricted run (the drops are all from the reach probe run just before) | `outbound-watch.sh stop` |
| `reach.txt` | Which service ports each container can open, on the production definition alone, without host rules | `prototype/tests/e5-05/reach.sh` |
| `audit.txt`, `audit-breaks.txt` | The hardening audit with the new network checks; each break detected | `install/audit-hardening.sh`, `install/tests/test-audit.sh` |

Pending on the test host:
- a real reboot with systemd (`contingency-firewall.service`);
- a scan from a separate physical machine;
- the distribution's default firewall tooling (ufw or firewalld) running next to the template.
