# Fixture state for the test seed

The state files that `prototype/init/seed.sh` copies into a fresh config volume
(ticket E5-01), so a test stack starts as a working installation with an
administrator. They are `reference/state/*.example.toml` with one change: the
DKIM selector is `backup`, the selector the test DNS publishes
(`prototype/dns/dkim.conf`). The reference copies keep `contingency`, which the
render tests use.
