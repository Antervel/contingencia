# The host firewall template (ticket E5-05)

Rules for the appliance host, for **iptables** (iptables-nft or
iptables-legacy: whichever the Docker engine uses). Background and results:
`docs/NETWORK.md`.

**Why not only ufw or firewalld:** Docker publishes a port by rewriting the
packet's destination before the host's INPUT rules are consulted. The packet
is forwarded to the container and never reaches INPUT. A "deny port 8081 from
X" written by ufw or a firewalld zone **does not apply** to a published port.
The lab reproduced this (docs/NETWORK.md, section 7). The container rules
belong in the chain **DOCKER-USER**, which Docker consults first and never
flushes.

## Files

| File | What it is |
|---|---|
| `firewall.conf.example` | the settings: copy to `/etc/contingency/firewall.conf` (root, 0600) and replace every placeholder |
| `contingency-firewall.sh` | builds and loads the rules: `apply`, `trial SECONDS`, `confirm`, `remove`, `show`, `print` |
| `contingency-firewall.service` | systemd unit: loads the rules at boot, before Docker starts the containers |
| `test-from-outside.sh` | run **on an outside machine**: PASS or FAIL per port |

The published addresses and ports and the terminator's address are read from
the appliance settings file (`ENV_FILE`), so the two cannot disagree.

## What the rules do

In **DOCKER-USER** (chain `CT-DOCKER`), for connections arriving on the external
interface, matched by their original destination (the published address and port):

- mail (`CONTINGENCY_SMTP_BIND`): accepted from anyone;
- webmail (`CONTINGENCY_WEBMAIL_BIND`): accepted from `CONTINGENCY_TRUSTED_PROXY`
  only, dropped from everyone else;
- admin (`CONTINGENCY_ADMIN_BIND`): accepted from `MGMT_NET` only (no rule when it
  is on the loopback: reach it through an SSH tunnel);
- anything else forwarded from outside towards a container: dropped
  (`DROP_OTHER_FORWARD`);
- outgoing: the webmail and admin bridges (`ct-web`, `ct-admin`) never reach the
  outside; with `RESTRICT_OUTBOUND=yes`, the mta (bridge `ct-edge`) may open
  TCP 25 (and main's port, if it is not 25) and DNS to `RESOLVERS` only.

In **INPUT** (chain `CT-INPUT`, with `HOST_INPUT=yes`): loopback, replies,
limited ping, SSH from `MGMT_NET`, DNS from the mta's bridge, `EXTRA_INPUT`;
everything else is dropped.

Drops are logged, at most 5 per minute, with the prefix `contingency-drop: `
(`LOG_DROPS=yes`).

## Safe procedure (remote host)

A rule list that locks the installer out is a real hazard. On a host you reach
over SSH:

1. Fill `/etc/contingency/firewall.conf`; check `MGMT_NET` contains the
   address you connect from (`echo $SSH_CLIENT`).
2. `contingency-firewall.sh print`: read the rules.
3. Keep your current session open. Run `contingency-firewall.sh trial 300`.
4. Open a **new** SSH session. If it fails, do nothing: the rules are removed by
   themselves after 300 seconds.
5. From an outside machine: `test-from-outside.sh --web PORT [--admin PORT]
   ADDRESS`, once from the terminator (`--allowed web`), once from the
   management network (`--allowed admin,ssh`), once from anywhere else.
6. `contingency-firewall.sh confirm`, then make them permanent:

   ```
   install -m 0755 contingency-firewall.sh /usr/local/sbin/
   install -m 0644 contingency-firewall.service /etc/systemd/system/
   systemctl daemon-reload && systemctl enable contingency-firewall.service
   ```

7. **Reboot, and repeat step 5.** A correct rule that is not loaded after a
   reboot protects nothing.

## Other firewall tools

- **ufw:** keep it for the host's own ports if you use it (SSH), but it cannot
  protect the published ports. Load this template as well (its INPUT part may
  be turned off with `HOST_INPUT=no`). ufw does not touch DOCKER-USER.
- **firewalld:** same as ufw. A `firewall-cmd --reload` can flush the direct
  rules of other tools: run `systemctl restart contingency-firewall` after any
  firewalld reload, or express the same rules as firewalld "direct rules" on the
  chain DOCKER-USER (same matches as the `print` output).
- **plain nftables** (no Docker iptables rules): not supported. Docker's own
  rules are iptables rules (through iptables-nft on recent distributions); the
  template must use the same back-end as the engine.
- **A network firewall in front of the host** (cloud security group, appliance
  firewall): the same table applies (docs/NETWORK.md, section 1). It does not
  see the trap at all, because it filters before the host. It is the simplest
  option, and the template is still useful against neighbours on the same
  network.

## Removing

`contingency-firewall.sh remove` deletes only its own chains and jumps;
DOCKER-USER stays, as Docker made it.
