# E2-02 experiment notes (ticket E2-02, hypothesis D2)

- 01: single domain (`Domain client.test`, `KeyFile`, `Selector backup`) - clean start,
  key loaded, no errors.
- 02: two domains via `KeyTable` + `SigningTable` (per-domain keys) - clean start, healthy.
- 03: two domains via `Domain` list + single `KeyFile` - clean start, healthy (same key for
  both, baseline only).

Runbook (per ticket E2-02 "How to test"):
- `docker compose exec dkim sh -c 'ls -l /config/dkim; cat /config/dkim/*.conf'`
- `docker compose restart dkim`
- `docker compose logs dkim | tail -30`
- Break one entry deliberately (bad key path) and check the milter's reaction:
  refuses to start, or starts and skips that domain? Record which, with the log lines.
- Remove one domain from the config and confirm the log shows only the other.
- Add a third dummy domain and confirm it appears.
