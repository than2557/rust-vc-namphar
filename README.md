# Namphar VC

Namphar VC is a self-hosted and cloud-hostable desktop chat and voice platform
for Windows and Linux, inspired by Discord, Element and Telegram. The desktop
client is built with Tauri 2 + React/TypeScript; the backend is a Rust/Axum
modular monolith backed by PostgreSQL.

See [`docs/roadmap.md`](docs/roadmap.md) for the full phased plan,
[`docs/architecture/overview.md`](docs/architecture/overview.md) for the
system design, and [`docs/releases.md`](docs/releases.md) for how to install
and update the desktop client. Phases 0-7 are implemented, bringing the
desktop client through a production release pipeline (signed installers,
auto-update, server onboarding).

## Status

| Area | Status |
|---|---|
| Monorepo / Cargo workspace / Tauri + React scaffold | Done |
| PostgreSQL schema (all domains) + reversible migrations | Done |
| Auth: register, login, refresh (rotating), logout, `/me`, all-devices logout | Done, tested against a live database |
| Desktop login/register UI, secure refresh-token storage | Done |
| Real-time messaging, P2P voice, group voice (LiveKit) | Done (Phases 2-4) |
| Full messaging features: edits/tombstones, reactions, attachments, search, notifications, profiles | Done (Phase 5) |
| Security hardening: rate limiting, input validation, TLS/dependency/secret verification, backup/restore | Done (Phase 6) |
| Desktop production release: signed MSI/NSIS/AppImage/DEB installers, auto-update, server onboarding, release CI | Done (Phase 7) — see [`docs/releases.md`](docs/releases.md) |
| Docker Compose deployment (Postgres, Redis, LiveKit, Coturn, Caddy, API) | Config written; full-stack `docker compose up` not yet exercised end-to-end |

## Repository layout

```
apps/desktop/        Tauri 2 desktop shell + React/TypeScript/Vite/Tailwind frontend
services/api-server/ Axum REST + (future) WebSocket server binary
crates/               Rust workspace crates (see docs/architecture/system-design.md)
  core/               Shared AppError / AppState
  config/             Env-based configuration
  auth/               Register/login/refresh/logout business logic
  database/           SQLx pool, migrations runner, repositories
  security/           Argon2id password hashing, JWT access/refresh tokens
  protocol/           Shared REST DTOs + WebSocket envelope types
  messaging/          Stub - Phase 2
  signaling/          Stub - Phase 3 (P2P WebRTC signaling)
  voice/              Stub - Phase 4 (LiveKit token minting)
  common/              Small shared utilities (ids, pagination, time)
migrations/           SQLx reversible SQL migrations (identity, messaging, voice, notifications, administration)
infrastructure/       Docker Compose services: Caddy, Coturn, LiveKit, API Dockerfile
docs/                 Architecture, API, database, security and roadmap docs
```

## Prerequisites

- Rust (stable, 2024 edition support) + Cargo
- Node.js 20+ and npm
- Docker + Docker Compose (for Postgres/Redis/LiveKit/Coturn/Caddy)
- `sqlx-cli`: `cargo install sqlx-cli --no-default-features --features postgres,rustls`
- Windows: WebView2 runtime (preinstalled on Windows 11) + MSVC build tools
- Linux: WebKitGTK 4.1 + standard Tauri system dependencies

## Local development

1. Copy the environment template and adjust secrets:

   ```powershell
   Copy-Item .env.example .env
   ```

2. Start the datastore (and, once implemented end-to-end, the rest of the
   stack) with Docker Compose:

   ```powershell
   docker compose up -d postgres redis
   ```

3. Run database migrations:

   ```powershell
   $env:DATABASE_URL = "postgres://rusttalk:change-me-dev-only@localhost:5432/rusttalk"
   sqlx migrate run --source migrations
   ```

4. Run the API server:

   ```powershell
   cargo run -p namphar-vc-api-server
   ```

   `GET http://localhost:8080/health` should report `{"status":"ok"}`.

5. Run the desktop app in development mode:

   ```powershell
   cd apps/desktop
   npm install
   npm run tauri dev
   ```

   This opens a native window with the login/register screen, talking to the
   API server at `VITE_DEFAULT_API_URL` (see `.env.example`).

## Testing

```powershell
# Rust: formatting, lints, unit tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Database integration tests (needs DATABASE_URL pointed at a migrated DB)
cargo test -p namphar-vc-database --test repositories

# Frontend
cd apps/desktop
npm run typecheck
npm run lint
npm run build
```

The SQLx queries in `crates/database` are compile-time checked against the
schema; `crates/database/.sqlx` is the offline query cache, so `cargo build`
works without a live database (set `SQLX_OFFLINE=true` explicitly if a stale
local `.env`/`DATABASE_URL` would otherwise cause `sqlx::query!` to try a live
connection). Regenerate the cache after changing a query with:

```powershell
cd crates/database
cargo sqlx prepare
```

## License

MIT (see [`LICENSE`](LICENSE)).
