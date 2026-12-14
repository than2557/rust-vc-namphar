# Multi-stage build for the Namphar VC API server (services/api-server).
# Build context must be the repository root (see docker-compose.yml).

FROM rust:1.100-slim-bookworm AS builder
WORKDIR /build

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY services ./services
COPY apps/desktop/src-tauri ./apps/desktop/src-tauri
COPY migrations ./migrations
COPY .sqlx ./.sqlx

# sqlx's query!/query_as! macros check each query's SQL against a real
# Postgres schema at compile time by default - there's no database reachable
# during `docker build`, so this builds from the committed .sqlx cache
# (`cargo sqlx prepare --workspace`) instead of a live DATABASE_URL.
ENV SQLX_OFFLINE=true

RUN cargo build --release -p namphar-vc-api-server

FROM debian:bookworm-slim AS runtime
WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --shell /usr/sbin/nologin rusttalk

COPY --from=builder /build/target/release/namphar-vc-api-server /usr/local/bin/namphar-vc-api-server
# Migrations are embedded into the binary at compile time via sqlx::migrate!()
# and run automatically on startup; nothing further is needed on disk here.

# ATTACHMENTS_DIR/AVATARS_DIR default to ./data/{attachments,avatars}, created
# on startup if missing (attachment_storage.rs) - but the process runs as the
# unprivileged `rusttalk` user below, which can't create anything under /app
# unless this directory already exists and is owned by it.
RUN mkdir -p /app/data && chown -R rusttalk:rusttalk /app/data

USER rusttalk
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/namphar-vc-api-server"]
