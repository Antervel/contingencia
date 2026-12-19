# Prototype scenario tests (ticket E1-11)

Automated scenario suite for the mta + imap prototype. Runs against the real
Docker Compose stack (no mocks).

## Layout

```
prototype/tests/
├── run-all.sh              single entry point
├── README.md               this file
├── lib/
│   ├── sink.sh             Mailpit sink helpers (E1-02)
│   ├── mail.sh             shared helpers: reset, send, IMAP, queue
│   ├── smtp_send.py        SMTP test sender (python3 smtplib, swaks-compatible flags)
│   └── imap_check.py       IMAP test helper (count / read / wait)
└── scenarios/
    ├── 01_relay_main_up.sh
    ├── ...
    └── 20_empty_config_starts_cleanly.sh
```

## Prerequisites

- `docker compose up -d --build` has been run (mta, imap, main services running).
- `python3` with `smtplib` / `imaplib` available on the host (used by the helpers).
- `curl` available for the sink helpers.
- On a Windows host (Git Bash): run with
  `MSYS2_ARG_CONV_EXCL='/data;/config;/tmp;/var;/etc;/run;/verify;/keys;/usr'`. Otherwise
  Git Bash rewrites container paths given to `docker` (for example `/data/config/...`
  becomes `C:/Program Files/Git/data/config/...`), and scenario 20 cannot put back the
  tables it empties, which breaks every later scenario. (`MSYS_NO_PATHCONV=1` is too broad:
  it also stops the conversion of the compose file path, and every compose call fails.)

## Usage

```
prototype/tests/run-all.sh                # all scenarios, expect all pass
prototype/tests/run-all.sh --only 08     # catch-all scenario only
prototype/tests/run-all.sh --keep        # leave the stack running after the run
```

## Interpreting failures

- Each scenario resets state first (empty sink, empty queue, empty mailboxes).
- `run-all.sh` prints one line per scenario: PASS or FAIL with its name, plus a
  summary and a non-zero exit code if any scenario fails.
- On failure, the scenario prints relevant evidence (via `pass`/`fail` helper and
  the underlying helper output).

## Adding a scenario

1. Add `prototype/tests/scenarios/NN_<name>.sh` which sources
   `../lib/mail.sh`, calls `reset_state`, runs the checks and reports via
   `pass`/`fail`.
2. Add the scenario number to the ordered list expectation in `run-all.sh`
   (scenarios are picked up by sorted glob `NN_*`).
3. Update the scenario table in `sdlc/components/mta_imapd/tickets/E111.md` if
   needed.

## Determinism notes

- No sleeps longer than needed; helpers `wait_for_sink` and `imap_wait_ready`
  poll with timeouts (the common source of flaky tests).
- Scenarios must not share state; each resets state first.

## DKIM harness (Epic 2, ticket E2-04)

The DKIM half of the prototype has its own helper library and compose services, kept
separate from the mta/imap scenario suite.

### Layout

```
prototype/tests/
├── run-all.sh              mta/imap scenario suite entry point
├── README.md               this file
├── lib/
│   ├── stack.sh             stack helpers ($COMPOSE, ensure_services)
│   ├── mail.sh              mail helpers (reset/send/IMAP/queue)
│   ├── smtp_send.py         SMTP test sender
│   ├── imap_check.py        IMAP test helper
│   └── dkim.sh              DKIM harness helpers (E2-04)
├── scenarios/               mta/imap scenarios (E1-11 … E1-20)
└── ...

verify/                      test-only DKIM verifier container (compose profile "test")
prototype/dns/dkim.conf      test-only dnsmasq TXT records (compose profile "test")
prototype/keys/              throwaway signing keys
docs/evidence/E2-04/        calibration evidence
```

### Services (compose profile `test`)

- `dns` (profile `test`): dnsmasq answering TXT `_domainkey` records for the fixture
  signing domains. Not started in normal use.
- `verify` (profile `test`): independent DKIM verifiers (dkimpy baseline + OpenDKIM
  `opendkim-testmsg`). Not started in normal use.

### Helpers

Source `prototype/tests/lib/dkim.sh` (or call the scripts directly):

```
sh prototype/tests/lib/dkim.sh verify <file>            # both verifiers on a raw message
sh prototype/tests/lib/dkim.sh signature-info <file>   # DKIM-Signature tags (d=, s=, a=, c=, h=)
sh prototype/tests/lib/dkim.sh count-signatures <file> # number of DKIM-Signature headers
```

`dkim_verify <file>` pipes the raw message into the verify container
(`docker compose --profile test exec -T -i verify python3 /verify/verify_msg.py -`),
runs both verifiers, prints one line per verifier and returns non-zero if either fails.

### Running the harness by hand

```
docker compose --profile test up -d dns verify

# DNS checks
docker compose --profile test exec verify dig +short TXT backup._domainkey.client.test
docker compose --profile test exec verify dig +short TXT backup._domainkey.nonexistent.test   # no answer

# Verification on a saved raw message
sh prototype/tests/lib/dkim.sh verify docs/evidence/E2-04/good.eml        # both PASS
sh prototype/tests/lib/dkim.sh verify docs/evidence/E2-04/tampered.eml    # both FAIL

# Signature tags / count
sh prototype/tests/lib/dkim.sh signature-info docs/evidence/E2-04/good.eml
sh prototype/tests/lib/dkim.sh count-signatures docs/evidence/E2-04/good.eml
```

### Adding a record for a new test domain

1. Generate a throwaway key (see E2-03: `openssl genrsa -out <key> 2048`).
2. Add the TXT record to `prototype/dns/dkim.conf`
   (`<selector>._domainkey.<domain>` → `v=DKIM1; k=rsa; p=<base64 public key>`).
3. Restart the `dns` service: `docker compose --profile test restart dns`.

### Calibration

Known-good / known-bad calibration evidence lives in `docs/evidence/E2-04/`:

- good → both verifiers PASS;
- tampered (body or Subject changed after signing) → both FAIL;
- mismatch (signed with one key, claiming another domain) → both FAIL;
- nokey (domain without a DNS record) → both FAIL, no crash.

## Adding a scenario

1. Add `prototype/tests/scenarios/NN_<name>.sh` which sources
   `../lib/mail.sh`, calls `reset_state`, runs the checks and reports via
   `pass`/`fail`.
2. Add the scenario number to the ordered list expectation in `run-all.sh`
   (scenarios are picked up by sorted glob `NN_*`).
3. Update the scenario table in `sdlc/components/mta_imapd/tickets/E111.md` if
   needed.

## Determinism notes

- No sleeps longer than needed; helpers `wait_for_sink` and `imap_wait_ready`
  poll with timeouts (the common source of flaky tests).
- Scenarios must not share state; each resets state first.
