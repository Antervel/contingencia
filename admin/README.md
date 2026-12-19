# Admin service (`admin`) — developer and operator notes

The `admin` container is the Rust service of the Contingency Mail Appliance that
generates the configuration files of the other containers, controls them through
the Docker socket and serves the admin web interface.

- Source layout: `src/main.rs`, `src/state/`, `src/render/`, `src/secrets/`,
  `src/docker/`, `src/apply/`, `src/web/`, `src/status/` (module layout from the
  epic: section 5 of `sdlc/components/admin/EPIC.md`).
- Templates: `templates/` (server-rendered HTML).
- Static files: `static/` (one small script file and the stylesheet, no external
  resources, no JS build step).
- Tests: `tests/`.

## Build

```sh
docker compose build admin
docker compose up -d --build admin
docker compose ps admin          # healthy
curl -s http://127.0.0.1:18080/healthz   # ok   (prototype: host port 18080; release stack uses 127.0.0.1:8080)
docker image ls --format '{{.Repository}} {{.Size}}' | grep admin
```

## Run

```sh
docker compose up -d admin
docker compose logs admin
docker compose stop admin       # clean stop, exit code 0 within the grace period
```

The container runs as the non-root user `admin` (uid/gid 9999, created in the
Dockerfile); access to the Docker socket is granted through a supplementary group
at run time (compose variable `DOCKER_GID`, safe default `999`). Because the
socket is effectively root on the host, running as non-root is defense in depth
only, not a security boundary (see `docs/FINDINGS-E4.md`).

## Configuration (environment variables)

| Variable | Default | Required | Meaning |
|---|---|---|---|
| `CONTINGENCY_INTERNAL_DOMAIN` | – | **yes** | Name of the internal mailbox domain L (install-time value, technical.md section 4.3). |
| `CONTINGENCY_DATA_DIR` | `/data/config` | no | Data folder for the state files and the rendered files (`generated/`); the `config` volume, which the other services mount at `/config`. |
| `CONTINGENCY_KEYS_DIR` | `/data/dkim-keys` | no | Folder for the DKIM private keys. |
| `CONTINGENCY_BIND` | `0.0.0.0:8080` | no | Listen address inside the container. |
| `CONTINGENCY_PROJECT` | – | no | Compose project name. |
| `CONTINGENCY_LOG_LEVEL` | `info` | no | Log level. |
| `CONTINGENCY_DOCKER_SOCKET` | `/var/run/docker.sock` | no | Path of the Docker socket. |

The service refuses to start (clear message, non-zero exit) when
`CONTINGENCY_INTERNAL_DOMAIN` is missing or invalid.

## Web route

`GET /healthz` (unauthenticated, on purpose): answers only with the word `ok`
and a success status. No version, no details.

## Modules

| Module | Holds (from the epic) |
|---|---|
| `src/state/` | State model, validation, reading and writing the state files (E4-02). |
| `src/render/` | Renderers for every generated file and displayed text (E4-04). |
| `src/secrets/` | Password hashing and handling of plaintext secrets (E4-03). |
| `src/docker/` | Docker control layer: trait, real implementation, fake (E4-05). |
| `src/apply/` | Apply pipeline: plan, execute, verify, rollback, journal, reconcile (E4-06 onwards). |
| `src/web/` | Admin web routes, sessions, authentication, security headers (E4-10). |
| `src/status/` | Health, queue, logs, operations (E4-14). |

## Development commands

```sh
cargo fmt --check
cargo clippy -- -D warnings
cargo test
```

## Logs

Plain readable line format on standard output, via `tracing` + `tracing-subscriber`
(`CONTINGENCY_LOG_LEVEL`, default `info`). No code may log a password, a hash, a
key or a request body.

## Notes and pitfalls

- The build uses the committed `Cargo.lock`; builds are run with `--locked`.
- The Docker socket is mounted into this service and into no other service.
- A build that downloads dependencies at image build time without the lock file
  gives different images on different days; the build stage always uses the
  committed lock file.
