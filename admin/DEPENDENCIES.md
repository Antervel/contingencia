# Admin service dependencies (Epic 4, ticket E4-01)

One line per dependency of the `admin` crate: what it is for, why it is not avoided,
and its license.

| Crate | Purpose | Why not avoided | License |
|---|---|---|---|
| `anyhow` | Error handling in `main` and the handlers (technical.md section 4.2: errors) | Short, ergonomic error type for binaries; library code uses `thiserror` (E4-02). | MIT OR Apache-2.0 |
| `axum` | HTTP server and routing, with the `/healthz` handler (technical.md section 4.2: web server) | The chosen web framework; async, tokio-native, no framework needed beyond it. | MIT OR Apache-2.0 |
| `argon2` | Administrator password hash: Argon2id (version 0x13, parameters decided in ticket E4-03, part 2) (technical.md section 4.2, ticket E4-03). | The design fixes Argon2 for the administrator's own password (technical.md section 4.2: "Admin password hash: `argon2`"); the crate is the pure-Rust implementation, so no call into a C library is needed in this container. | MIT OR Apache-2.0 |
| `rand` | Secure randomness for generated mailbox passwords (ticket E4-03, part 1) | The password generator must draw from a secure random source, not from a clock or a counter; `rand` uses the OS CSPRNG through `getrandom`. | MIT OR Apache-2.0 |
| `sha-crypt` | Mailbox password hash: SHA-512 crypt into the Modular Crypt Format string (`$6$salt$hash`) that Dovecot reads natively (technical.md sections 4.2 and 3.2, ticket E4-03). | The design fixes SHA-512 crypt as the mailbox password scheme (Epic 1); the crate is the pure-Rust implementation of the same algorithm, so no call into a C library is needed in this container and the format produced is the one Dovecot verifies. | MIT OR Apache-2.0 |
| `thiserror` | Error type derivation for library modules (technical.md section 4.2: errors) | Purpose-built derive for library errors. | MIT OR Apache-2.0 |
| `tokio` | Async runtime, signal handling (ctrl-c, SIGTERM for clean shutdown) (technical.md section 4.2: async runtime) | Async runtime for axum and the graceful-shutdown signal handling. | MIT OR Apache-2.0 |
| `tracing` | Structured-ish logging events (technical.md section 4.2: logging) | Observability facade used by the handlers and modules. | MIT OR Apache-2.0 |
| `tracing-subscriber` | Subscriber writing plain readable lines to standard output, with `env-filter` from `CONTINGENCY_LOG_LEVEL` (technical.md section 4.2: logging) | Configurable filter; logs to stdout only. | MIT OR Apache-2.0 |
| `zeroize` | Memory wiping of the plaintext secret when it goes out of scope (ticket E4-03, part 3) | Without explicit wiping the plaintext stays in the memory of the process; the design requires overwriting it when the secret is dropped. | MIT OR Apache-2.0 |
| `askama` (0.12, no default features) | Page templates compiled with the service (ticket E4-10; technical.md section 4.2) | Compile-time checked, auto-escaped HTML; no template engine at run time and no template files to ship. | MIT OR Apache-2.0 |
| `tower` (dev, `util`) | The web tests call the router in-process (`ServiceExt::oneshot`, ticket E4-10) | Already a dependency of axum; only the test helper feature is added. | MIT |

Dependencies for later tickets are added by those tickets, each with its own line
here (E4-02 … E4-17).

## Static files served by the service

| File | Version | SHA-256 | Source |
|---|---|---|---|
| `static/htmx.min.js` | htmx 2.0.4 | `e209dda5c8235479f3166defc7750e1dbcd5a5c1808b7792fc2e6733768fb447` | unpkg.com and cdn.jsdelivr.net (same checksum), BSD-2-Clause |
| `static/style.css` | ours | (in the repository) | ticket E4-10 |

The pages load only these two files, from the service itself.

## Dependency policy

- No dependency is added "because it might be useful"; each addition needs a line
  here and a reason in the ticket that adds it.
- The build uses the committed `Cargo.lock`; the image build stage compiles with
  `--locked`.
- CI runs formatting check, linter with warnings as errors and unit tests (fast
  stage, ticket E4-01), and the dependency check: `cargo deny check` with the
  policy in `admin/deny.toml` (every known vulnerability fails; permissive
  licenses only, the list there; crates.io only).
