# admin container: Rust admin service (Epic 4, ticket E4-01).
#
# Multi-stage build (ticket E4-01, technical.md section 4):
#   - build stage: pinned Rust toolchain image (rust:1.88-slim, toolchain version
#     recorded in docs/FINDINGS-E4.md), compiles the binary from the committed
#     Cargo.lock only;
#   - final stage: small Debian image carrying the binary, the templates and the
#     static files, and nothing else (no compiler, no source, no Rust libraries).
FROM rust:1.88-slim AS build

WORKDIR /src

COPY admin/Cargo.toml admin/Cargo.lock ./
COPY admin/src ./src
# The page templates are compiled in (askama) and the static files are
# included in the binary (ticket E4-10).
COPY admin/templates ./templates
COPY admin/static ./static

# Test builds only (ticket E5-09): e.g. FEATURES=test-migration. A release
# image is built without features (CI checks the binary).
ARG FEATURES=""
RUN cargo build --release --locked ${FEATURES:+--features "$FEATURES"}

FROM debian:trixie-slim

# No package beyond the base (ticket E5-03): the service needs no TLS
# certificates (it only talks to the Docker socket) and bash is in the base.

COPY --from=build /src/target/release/admin /usr/local/bin/admin
COPY admin/templates/ /usr/local/share/admin/templates/
COPY admin/static/ /usr/local/share/admin/static/

# Non-root runtime user (ticket E4-01): the Docker socket access is granted
# through a supplementary group at run time (compose `group_add`); because the
# socket is effectively root on the host, this is defense in depth only (see
# docs/FINDINGS-E4.md and admin/README.md).
RUN groupadd --system --gid 9999 admin \
    && useradd --system --uid 9999 --gid 9999 --home-dir /var/lib/admin --shell /bin/false admin \
    && mkdir -p /data/config /data/dkim-keys /var/lib/admin \
    && chown -R admin:admin /data /var/lib/admin

USER admin
EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/admin"]
