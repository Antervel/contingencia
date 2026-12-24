# Network exposure and the host firewall (ticket E5-05)

What the appliance exposes, what it connects to, how its containers are
separated, and how the host firewall must be written so that it really applies
to the published ports. Evidence: `docs/evidence/E5-05/`. Results:
`docs/FINDINGS-E5.md`, section E5-05.

## 1. The exposure table

**Inbound** (to the appliance host):

| Port (host) | Protocol | Source allowed | Destination | Purpose | Container |
|---|---|---|---|---|---|
| 25 (`CONTINGENCY_SMTP_BIND`) | TCP | anyone (the internet, the client's MX path) | the address in `CONTINGENCY_SMTP_BIND` | mail in (MX), TLS optional (E5-04) | mta, port 25 |
| `CONTINGENCY_WEBMAIL_BIND` (for example 8081) | TCP (plain HTTP) | the client's web terminator only (`CONTINGENCY_TRUSTED_PROXY`) | the address in `CONTINGENCY_WEBMAIL_BIND` | webmail, behind the terminator's TLS | webmail, port 80 |
| `CONTINGENCY_ADMIN_BIND` (default 127.0.0.1:8080) | TCP (plain HTTP) | the management network only, or the loopback through an SSH tunnel | the address in `CONTINGENCY_ADMIN_BIND` | the admin interface | admin, port 8080 |
| 22 (host) | TCP | the management network only | the host | remote login to the host. **Outside the product, inside the same risk**: an assumption of the installation | none (the host's sshd) |

Nothing else answers: not IMAP (143), LMTP (24), authentication (12345),
submission (587), the signer (8892), nor the Docker API (the socket file is
never published on the network).

**Outbound** (from the appliance):

| Destination | Port | Protocol | Purpose | Who |
|---|---|---|---|---|
| main | 25 (or the port of main's transport) | TCP | the relay to the client's main server | mta |
| the internet | 25 | TCP | mail sent from the webmail to outside recipients | mta |
| the host's resolvers | 53 | UDP, TCP | name resolution (MX, A, main's name) | mta, through Docker's resolver |
| time servers | 123 | UDP | time synchronization | **the host** (no container keeps its own time) |
| the image registry | 443 | TCP | image pulls, **at install and upgrade only**; not needed with the offline bundle (E5-09) | the host's Docker engine |

Nothing else, in normal operation. The watch of every connection opened
during the whole scenario suite (section 6) confirms it.

## 2. Published-port bindings

Each published port is bound to the explicit address of its setting
(`address:port`), never to "all addresses" by default:

- the production definition has no default address for 25 and the webmail
  (the settings are required) and binds the admin to 127.0.0.1 by default;
- the readiness check (`install/preflight.sh`) warns when an address is
  `0.0.0.0` and **refuses an IPv6 address** (section 5);
- the static check (`install/tests/check_compose.py`) fails a port published
  without an address.

Check on the host: `docker compose ps --format 'table {{.Name}}\t{{.Ports}}'`.

## 3. The Docker firewall trap, and the template

Docker publishes a port by rewriting the destination of the incoming packet
(DNAT) **before** the host's INPUT rules are consulted: the packet is then
forwarded to the container and never passes through INPUT. A rule written in
INPUT, which is what ufw and firewalld zones write by default, **does not
protect a published port**. The lab reproduced it (section 7).

Docker consults the chain **DOCKER-USER** before its own forwarding rules, and
never flushes it. The template puts the container rules there, and matches
the **original** destination of each connection (the published address and
port) through the connection tracker (`-m conntrack --ctorigdst ...
--ctorigdstport ...`).

The template is in `install/firewall/`:

- `contingency-firewall.sh`: builds the rules from the appliance settings file
  (published addresses, terminator) and `firewall.conf` (external interface,
  management network, resolvers, options); `apply`, `trial SECONDS`,
  `confirm`, `remove`, `show`, `print`;
- `firewall.conf.example`: the settings, with placeholders to replace;
- `contingency-firewall.service`: loads the rules at boot, **before** Docker
  starts the containers;
- `test-from-outside.sh`: run on an outside machine, PASS or FAIL per port;
- `README.md`: the safe procedure, and the description for other tools.

Chosen tool: **iptables** (iptables-nft or iptables-legacy, whichever the
engine uses), because DOCKER-USER is an iptables chain. Docker's experimental
nftables back-end has no DOCKER-USER; the template does not support it.

## 4. Container segmentation

Each container joins only the networks of the containers it talks to:

| Network | Members | Kind | Why |
|---|---|---|---|
| edge (bridge `ct-edge`) | mta | bridge with a route out | port 25; outgoing mail and DNS |
| mailbox | mta, imap, webmail | internal (no route out of the host) | LMTP, authentication, IMAP, submission |
| signing | mta, dkim | internal | the milter |
| web (bridge `ct-web`) | webmail | bridge, no outgoing address translation | the published webmail port only |
| admin (bridge `ct-admin`) | admin | bridge, no outgoing address translation | the published admin port only |

A container only on internal networks cannot have a published port (Docker
ignores it; tested), so webmail and admin need a bridge of their own; their
outgoing traffic is dropped by the template (rules on `ct-web` and
`ct-admin`). The three bridge names are fixed so that the firewall can name
them: **one appliance per host**.

## 5. IPv6

**Decision: the appliance is IPv4 only** in this version. The published ports
are bound to IPv4 addresses; Docker then publishes nothing on IPv6, and the
appliance networks have IPv6 disabled. The readiness check refuses an IPv6
bind address, because the template has no IPv6 rules and a port published on
IPv6 would bypass them. The MX record points at an A record only (no AAAA for
the appliance's name). Tested in the lab (section 7).

## 6. Outbound restrictions

When the client restricts outbound traffic, the appliance needs exactly the
outbound lines of the table in section 1. With `RESTRICT_OUTBOUND=yes` the
template allows the mta TCP 25 to anywhere (main and the internet), main's
port if it is not 25 (`MAIN_ADDR`, `MAIN_PORT`), and DNS to `RESOLVERS`, and
drops (and logs) everything else. The webmail and admin bridges are always
dropped; the mailbox and signing networks have no route out at all.

- Docker's resolver forwards the containers' name lookups from the engine
  itself, so the host's own outbound policy must allow DNS to its resolvers.
- No container keeps its own time; the host synchronizes time (NTP, UDP 123).
- Image pulls (registry, TCP 443) are needed only at install and upgrade, by
  the host's engine; not with the offline bundle (E5-09).

Tested: the whole scenario suite with these rules loaded (108/108), while the
connection tracker recorded every connection opened. No container tried to
reach anything outside the appliance and its test services (no update check,
no certificate revocation lookup, no time synchronization from a container);
nothing waited on a blocked connection. In the lab, from inside each container:
the mta reaches TCP 25 and the resolver only; webmail, admin, imap and dkim
reach nothing outside.

## 7. Results

From the lab (`docs/evidence/E5-05/lab/`):

| Check | Result |
|---|---|
| The trap: an INPUT rule against a source on the webmail port | **no effect**: the port still answers, the rule counts 0 packets |
| The same rule in DOCKER-USER | blocks |
| Full TCP scan, management network | open: 22, 25, 8080 only |
| Full TCP scan, terminator | open: 25, 8081 only |
| Full TCP scan, stranger | open: 25 only |
| UDP (top 50), stranger | nothing answers |
| Internal ports at the host's external address, from the host | all closed; no Docker API listener |
| Internal ports from a stranger routed to the container networks | all closed (Docker 28 itself drops direct access; the template is a second layer) |
| IPv6 | nothing answers on the host's IPv6 address; no IPv6 publication |
| Each rule removed in turn | every rule whose effect a probe can see is detected (mail, terminator, management, SSH, final drops, the mta's outbound rules); the others are backstops covered by another layer |
| Reboot without the unit | the rules are gone: webmail and admin answer the stranger |
| Reboot with the rules loaded before Docker | Docker keeps them; all scans pass |

Pending on the test host: a reboot with systemd, a scan from a separate
physical machine, ufw or firewalld running next to the template.
