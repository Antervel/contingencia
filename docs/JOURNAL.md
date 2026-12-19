# Apply journal: format

The admin service keeps a journal of its applies in the config volume:
`/data/config/journal` (Epic 4, ticket E4-09). It is plain text, one record
per line, append-only. It holds no secret: step names, state identifiers,
counts and result texts only.

The journal is what lets the service repair itself after a crash: every line is
written and flushed to disk **before** the action it announces begins
(write-ahead), so the last lines of an interrupted apply say how far it got.
The operator guide refers to this file for emergencies; it is never edited by
hand.

## Line format

```
<run id> <time> <event> [<detail>]
```

- `run id`: `<seconds since the epoch>-<counter>`, unique across restarts. The
  staging folder of an apply is `apply-<run id>` in the config volume.
- `time`: UTC, RFC 3339, to the second (`2026-12-19T20:24:54Z`).
- `event` and `detail`:

| Event | Detail | Meaning |
|---|---|---|
| `begin` | `old=<state id> new=<state id> <plan summary>` | An apply begins, from the state `old` to the state `new`. |
| `step-begin` | step name | A step is about to run. |
| `step-end` | step name | The step ran. |
| `pending` | count | The pending-deletions list was written before the commit. |
| `commit-begin` | new state id | The new state files are about to be moved into place. |
| `commit` | new state id | The new state files are in place: the commit happened. |
| `end` | result text | The apply ended (applied, rolled back, refused). |
| `reconcile-begin` | (none) | A reconcile begins (at start, re-apply, repair). |
| `reconciled` | summary | The reconcile ended: what it found and fixed. |

A state id is a 64-bit FNV-1a hash of the canonical `settings.toml` and
`mail.toml`, in hexadecimal: it tells which state is on disk; it is not a
security measure.

Step names are those of the apply: `create-key:<domain>`, `stage`, `precheck`,
`snapshot`, `swap:<file>`, `reload:mta`, `restart:dkim`, `verify`, `pending`,
`commit`, `commit:settings.toml`, `commit:mail.toml`, `deletions`,
`delete-key:<domain>`.

## Reading it after a crash

The last apply (the last run with a `begin` record) that has no `end`, and no
later `reconciled`, was interrupted. Its last `step-begin` is the step it
reached.

- No `commit-begin`: the commit did not happen. The state on disk is the old
  one; the reconcile brings the live files and services back to it.
- `commit-begin` without `commit`: the commit had begun. The reconcile moves the
  remaining staged state files (`apply-<run id>/state/`) into place (roll
  forward), then makes the live files and services match the new state.
- `commit`: the new state is on disk; the reconcile finishes the pending
  deletions and the key deletions are reported if left.

## Size and damage

- The journal keeps the records of the last 20 runs. It is rotated by writing
  the kept lines to `journal.tmp`, syncing it and renaming it over `journal`, so
  a crash leaves either the old or the new file.
- A last line without its newline (a write cut by a crash) is ignored and
  reported; the next record starts on a line of its own. Lines that cannot be
  read are counted and skipped. An empty or missing journal is an empty history.
