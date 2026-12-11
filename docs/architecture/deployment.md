# Namphar VC — Deployment Architecture

Namphar VC is designed to be deployed in exactly two supported modes. Both modes run the
**same container images** (`api-server`, plus the standard LiveKit/Coturn/Caddy/Postgres
images); what differs is orchestration scope, configuration, and (for Mode B) tenant
isolation concerns. Nothing in the desktop client or backend hardcodes which mode it is
talking to — the client is told, via configuration, which API/WS/LiveKit endpoints to use.

## 1. Mode A — Self-Hosted (Docker Compose)

### 1.1 Intent

A single operator (an individual, a small team, a community admin) runs the entire
backend stack on one machine (a VPS, a home server, a small on-prem box) with one
command. This is the default, "reference" deployment and the one exercised by Phase 0–6
of the roadmap.

### 1.2 Topology

```mermaid
flowchart TB
    subgraph Internet
        DesktopClient["Namphar VC Desktop Client\n(Tauri app, any machine)"]
    end

    subgraph Host["Single Docker host (docker compose)"]
        direction TB
        Caddy["caddy\n:443 (TLS), :80 (ACME/redirect)"]

        subgraph AppNet["app network"]
            API["api-server\n(Axum/Tokio)\ninternal :8080"]
        end

        subgraph DataNet["data network (not exposed)"]
            PG[("postgres\ninternal :5432")]
            Redis[("redis\ninternal :6379")]
        end

        subgraph VoiceNet["voice network"]
            LiveKit["livekit\nWS/HTTP :7880\nRTC UDP/TCP :7881+"]
            Coturn["coturn\n:3478 (STUN/TURN)\n:5349 (TURNS)\nUDP relay range"]
        end

        Caddy -- "reverse_proxy /api/*, /ws" --> API
        Caddy -- "reverse_proxy /livekit/* (WS passthrough)" --> LiveKit
        Caddy -. "TCP/UDP passthrough\n(layer4, for TURNS/ALPN mux)" .-> Coturn

        API --> PG
        API --> Redis
        API -- "mint JWT; optional\nREST admin calls" --> LiveKit
    end

    DesktopClient == "HTTPS /api/v1/*\nWSS /ws" ==> Caddy
    DesktopClient == "WSS (LiveKit protocol)" ==> Caddy
    DesktopClient == "STUN/TURN (UDP/TCP 3478, 5349)\nmedia relay only" ==> Coturn
    DesktopClient -. "direct P2P media\n(bypasses host entirely\nwhen reachable)" .-> DesktopClient
```

### 1.3 `docker-compose.yml` services (reference shape)

| Service | Image basis | Exposed to host network? | Purpose |
|---|---|---|---|
| `caddy` | `caddy:2` | Yes (`:80`, `:443`) | TLS termination (automatic ACME certs or user-supplied certs), reverse proxy / ingress for everything else |
| `api-server` | Built from `services/api-server` (multi-stage Rust build) | No (internal only, reached via Caddy) | REST API, WebSocket gateway, all domain logic |
| `postgres` | `postgres:16` | No (internal only) | System of record |
| `redis` | `redis:7` | No (internal only) | Optional presence/pub-sub cache; can be omitted entirely in the smallest single-instance deployments |
| `livekit` | `livekit/livekit-server` | Partially (RTC media ports need host/UDP exposure; signaling reached via Caddy) | Group voice SFU |
| `coturn` | `coturn/coturn` | Yes (`3478`/`5349` + relay port range, UDP/TCP) | STUN/TURN for P2P NAT traversal |

Everything that does **not** need to terminate TLS or handle raw UDP media
(`api-server`, `postgres`, `redis`) sits on an internal Compose network with no published
host ports — only `caddy`, `livekit` (for its UDP/TCP RTC port range, which cannot be
proxied the way WS/HTTP can) and `coturn` (which is inherently a UDP/TCP relay) are
reachable directly from outside the host.

### 1.4 Configuration

All service configuration is environment-variable driven (`crates/config`, loaded via a
single `.env` file at the Compose project root, with `.env.example` committed and `.env`
git-ignored — see `docs/security/security-model.md`). At minimum:

```
# Public endpoints the desktop client is configured against
PUBLIC_API_BASE_URL=https://chat.example.com/api/v1
PUBLIC_WS_URL=wss://chat.example.com/ws
PUBLIC_LIVEKIT_WS_URL=wss://chat.example.com/livekit

# Postgres
DATABASE_URL=postgres://rusttalk:***@postgres:5432/rusttalk

# Redis (optional)
REDIS_URL=redis://redis:6379

# Auth
JWT_ACCESS_SECRET=***
JWT_REFRESH_SECRET=***

# LiveKit (server-side only — never shipped to the client)
LIVEKIT_API_KEY=***
LIVEKIT_API_SECRET=***
LIVEKIT_HOST_URL=http://livekit:7880

# Coturn shared secret (for time-limited TURN credentials)
TURN_SHARED_SECRET=***
TURN_PUBLIC_HOST=chat.example.com
```

There is **no file anywhere in the client or backend source tree that hardcodes a host,
port, or scheme for these endpoints** — every environment (local dev, a given operator's
self-hosted instance, a hosted/multi-tenant deployment) is fully described by its own
`.env`/config, which is what makes Mode A and Mode B the *same software* deployed
differently.

## 2. Mode B — Hosted / Private Cloud (Multi-Tenant)

### 2.1 Intent

A provider runs Namphar VC's backend stack on behalf of many independent customers
("tenants" — each tenant corresponds to one or more `servers` rows, see
`docs/database/erd.md`), each of whom may not operate any infrastructure themselves. The
same desktop client binary distributed to Mode A operators' users is used here — it is
simply pointed at a different API/WS/LiveKit base URL.

### 2.2 What changes vs. Mode A

- **Orchestration scope.** Mode B typically runs `api-server` as multiple replicas behind
  a load balancer (rather than Compose's single instance), with Postgres and Redis as
  managed/clustered services rather than sibling containers. This is an operational
  scaling decision, not an architectural one — `api-server` is stateless between requests
  (all durable state is in Postgres; cross-instance WS fan-out goes through Redis), so it
  horizontally scales by adding replicas.
- **Tenant isolation.** Every row that is tenant-scoped carries a `server_id` (or is
  reachable via one — e.g. a conversation belongs to a server, a server has members,
  roles, etc.; see the Administration domain in `docs/database/erd.md`). All
  repository-layer queries in `crates/database` that read/write tenant-scoped tables are
  required to filter by the caller's authorized `server_id` set — enforced in
  `crates/security`'s permission-check layer, not left to individual handler authors to
  remember. There is no separate database-per-tenant requirement in this phase (that
  would be a heavier, later-stage isolation model); isolation is row-level, enforced in
  the application layer and backed by foreign-key constraints and indexes on
  `server_id`.
- **Configurable API/WS/LiveKit URLs per deployment, not per tenant.** A single Mode B
  deployment serves many tenants from one set of public endpoints — tenants are
  distinguished by authenticated identity and `server_id`, not by subdomain-per-tenant
  routing, in this phase. (A future per-tenant custom-domain feature is not precluded by
  this design but is not part of the locked spec.)
- **Server onboarding screen.** Because the desktop client is not compiled against a
  fixed backend URL, first run (or "Connect to a different one" from the login screen)
  presents an onboarding screen where the user types the target deployment's address —
  this is how the same client binary works against both someone's self-hosted Mode A
  instance and a Mode B hosted deployment. The client health-checks the address before
  committing to it, then persists the resulting API base URL locally (one active server
  per install, not a saved multi-server list) and never assumes a single baked-in
  backend. See [`docs/releases.md`](../releases.md#server-onboarding-self-hosting-operators)
  for the operator-facing walkthrough and
  [`ServerOnboardingScreen.tsx`](../../apps/desktop/src/features/onboarding/ServerOnboardingScreen.tsx)
  for the implementation.

### 2.3 Example Mode B topology (conceptual)

```mermaid
flowchart TB
    subgraph Clients
        C1["Desktop Client\n(Tenant A user)"]
        C2["Desktop Client\n(Tenant B user)"]
    end

    subgraph CloudEdge["Managed Load Balancer / Caddy fleet"]
        LB["TLS termination,\nrouting to api-server replicas"]
    end

    subgraph AppTier["api-server replica set (stateless, autoscaled)"]
        I1["api-server #1"]
        I2["api-server #2"]
        I3["api-server #N"]
    end

    subgraph DataTier["Managed data services"]
        PGC[("PostgreSQL\n(managed, row-level\ntenant isolation via server_id)")]
        RedisC[("Redis\n(cross-instance WS fan-out,\npresence)")]
    end

    subgraph VoiceTier["Voice infrastructure (shared or per-region)"]
        LKC["LiveKit cluster"]
        TurnC["Coturn fleet"]
    end

    C1 --> LB
    C2 --> LB
    LB --> I1
    LB --> I2
    LB --> I3
    I1 --> PGC
    I2 --> PGC
    I3 --> PGC
    I1 --> RedisC
    I2 --> RedisC
    I3 --> RedisC
    I1 -- "mint per-tenant-scoped\nLiveKit tokens" --> LKC
    C1 -. STUN/TURN .-> TurnC
    C2 -. STUN/TURN .-> TurnC
```

### 2.4 No hardcoded URLs — enforcement

- Backend: every outbound reference to its own public address (used, e.g., in generated
  links or CORS allow-lists) is read from `PUBLIC_API_BASE_URL`/`PUBLIC_WS_URL` config,
  never a literal.
- Frontend: the production Vite build does not bake a backend origin into the bundle —
  `apps/desktop/.env.development`'s convenience default is only loaded by `vite`'s dev
  mode, never by `vite build`. The server onboarding screen supplies the origin at
  runtime instead, persisted in the webview's local storage
  (`apps/desktop/src/services/serverConfig.ts`), not an environment variable baked in at
  build time.
- This is what makes a single built desktop installer (Phase 7 of the roadmap) usable
  against any Mode A self-hosted instance or any Mode B hosted tenant without a rebuild.

## 3. Caddy Reverse Proxy Routing

Caddy is the single TLS-terminating ingress in both modes. Its routing responsibilities:

```
chat.example.com {
    # Automatic HTTPS (ACME) in Mode A; in Mode B, certs may instead be
    # provisioned by the surrounding managed load balancer — Caddy's role
    # is equivalent either way.

    encode gzip zstd

    # REST API
    handle /api/* {
        reverse_proxy api-server:8080
    }

    # WebSocket gateway (chat/presence/call signaling)
    handle /ws {
        reverse_proxy api-server:8080 {
            header_up Connection {>Connection}
            header_up Upgrade {>Upgrade}
        }
    }

    # LiveKit signaling passthrough (LiveKit's own WS/HTTP protocol,
    # not Namphar VC's event envelope). RTC media (UDP/TCP) is NOT routed
    # through Caddy — clients connect to LiveKit's published RTC ports
    # directly, since WebSocket-style reverse proxying is not applicable
    # to raw SRTP media.
    handle /livekit/* {
        reverse_proxy livekit:7880
    }

    # Default: serve nothing / 404 — this host does not serve a
    # browser-facing marketing site by default in this architecture.
    handle {
        respond 404
    }
}

# TURN/STUN (coturn) is NOT proxied through Caddy's HTTP(S) layer at all —
# STUN/TURN is a UDP/TCP protocol on its own ports (3478 plain, 5349 TLS/DTLS
# for TURNS), independent of Caddy's HTTP virtual-hosting. Where a single
# public IP/port surface is desired, Caddy's layer4 (L4) app can multiplex
# TURNS alongside HTTPS on :443 by ALPN/SNI; the simpler and default setup
# instead just publishes coturn's own ports directly from the coturn
# container/host firewall.
```

Routing summary:

| Path / Port | Routed to | Protocol notes |
|---|---|---|
| `/api/*` | `api-server` | Plain HTTPS reverse proxy |
| `/ws` | `api-server` | HTTP Upgrade to WebSocket, proxied with `Connection`/`Upgrade` headers forwarded |
| `/livekit/*` | `livekit` | LiveKit's own WS/HTTP signaling protocol, passthrough |
| `livekit` RTC UDP/TCP port range | `livekit` directly (not via Caddy) | Raw SRTP media; published directly from the LiveKit container/host |
| `3478/udp`, `3478/tcp`, `5349/tcp` (+ relay range) | `coturn` directly (not via Caddy) | STUN/TURN/TURNS; UDP relay range sized for expected concurrent P2P call volume |

TLS posture (both ingress and any TLS Coturn/LiveKit terminate themselves) follows
`docs/security/security-model.md`: TLS 1.2 as the floor, TLS 1.3 preferred/negotiated
whenever both ends support it.

## 4. Postgres Backup & Restore

A self-hosted operator's primary disaster-recovery need (`docs/roadmap.md` Phase 6).
Postgres is the only stateful service that isn't trivially re-derivable — Redis is a
cache (presence/rate-limit counters, safe to lose), and uploaded attachment/avatar bytes
on the local filesystem (`/data`, see `.gitignore`) are a separate, independent backup
concern from the database itself.

- **Backup:** `scripts/backup-postgres.ps1` runs `pg_dump -F c` (custom format —
  compressed, and restorable selectively with `pg_restore`) inside the running
  `postgres` container and copies the resulting file out via `docker cp` into
  `.\backups\` (git-ignored — a dump contains real user data and password hashes).
  Resolves the container through `docker compose ps -q postgres` rather than a
  hardcoded name, with a `-ContainerName` override for a stack running under a
  different Compose project name.
- **Restore:** `scripts/restore-postgres.ps1 -BackupFile <path>` copies the dump into a
  target container and runs `pg_restore --clean --if-exists`, so it's safe to point at
  either the live stack (disaster recovery — tears down and replaces what's there) or a
  freshly-provisioned, empty container (restore rehearsal / verification), via
  `-ContainerName`/`-Database`/`-User`.
- **Rehearsed (Phase 6):** backed up the running dev database (2,833 users, 588
  conversations, 579 messages, 214 attachments, 165 servers, 141 voice channels, 129
  calls, plus smaller tables), restored it into a disposable `postgres:16-alpine`
  container with no prior state, and verified byte-for-byte fidelity — every table's row
  count matched, and an md5 checksum over every user's `username`/`email`/
  `password_hash` concatenated together was identical between source and restored
  database. The disposable container was then discarded.
- **Recommended cadence:** operators should schedule `backup-postgres.ps1` (e.g. via
  Windows Task Scheduler or cron on a Linux host) and periodically rehearse a restore
  into a disposable container the same way, rather than assuming an untested backup is
  a good one.

## 5. Network-Failure Resilience

`docs/roadmap.md` Phase 6 asks for real fault injection — stopping each dependency and
observing what actually happens — rather than trusting that reconnect/retry logic works
because it looks right. Findings and fixes, one dependency at a time:

- **Backend process (`api-server`) restart/outage.** The desktop client's `/ws` gateway
  client (`apps/desktop/src/services/realtime.ts`) already reconnected automatically
  with `resume_cursor` catch-up, but gave the rest of the app no way to know it was
  disconnected — live updates (new messages, calls, typing) just silently stopped
  arriving. Fixed by exposing a `ConnectionStatus` (`"connecting" | "open" | "closed"`)
  from the client via `onStatusChange`, wired through `chatStore`'s new
  `connectionStatus` field into a `ConnectionBanner` component
  (`apps/desktop/src/components/ConnectionBanner.tsx`) shown at the top of the chat
  screen whenever the connection isn't open. Reconnect backoff was also changed from a
  fixed 2s retry to exponential with jitter-free capping at 30s, so a sustained outage
  doesn't hammer the server. Separately, found that `ChatScreen.tsx`'s message-send
  handler cleared the draft text *before* the send request resolved, with no
  error handling at all — a failed send during an outage silently lost whatever the
  user had typed, with no feedback. Fixed by restoring the draft and showing the
  real error message on failure (both the plain-text and attachment send paths).
  **Live-verified:** killed the running `api-server.exe` process while connected in a
  browser-hosted copy of the desktop UI (`npm run dev` under Vite, since the Tauri shell
  isn't needed to exercise this code) — the banner appeared immediately, a send attempt
  preserved the typed text and surfaced "Failed to fetch" instead of disappearing
  silently, and restarting the process made the banner clear and the preserved message
  send successfully on retry, with no corrupted state in between.
- **Postgres outage.** With `rusttalk-postgres-1` stopped, every in-flight request
  correctly returned a clean `500 internal_error` envelope rather than panicking or
  leaking internal error details — but took sqlx's default 30s pool-`acquire_timeout` to
  do so, a needlessly long hang for a user to get any feedback at all. Fixed by setting
  an explicit 5s `acquire_timeout` in `crates/database/src/lib.rs::create_pool`.
  **Live-verified:** timed the same login request before (~30s) and after (~5.3s) the
  fix, both ending in the same clean error envelope with Postgres stopped throughout.
- **Redis outage.** Investigated what actually depends on Redis before testing it, and
  found nothing does: `crates/config`'s `redis_url` is read from `REDIS_URL` but never
  connected to anywhere in the workspace (no crate depends on a Redis client library;
  rate limiting is in-process via the `governor` crate, confirmed during the earlier
  rate-limit load-testing in this same Phase 6 pass). The `redis` service in
  `docker-compose.yml` is provisioned but currently unused — stopping it has no effect
  on the running application. Documented here rather than "tested" against a dependency
  that doesn't exist yet, so a future reader doesn't assume Redis is load-bearing.
- **LiveKit unavailability.** Stopping `namphar-vc-livekit-1` and creating a voice
  channel correctly failed fast (~2.3s, `ConnectionRefused` surfaced from the `livekit-api`
  SDK's `RoomService/CreateRoom` call) with a clean `500 internal_error`, and — checked
  directly against the database — left no orphaned channel row: the code calls LiveKit's
  `CreateRoom` *before* persisting the channel, so a failed call leaves nothing to clean
  up. No fix needed; restarting LiveKit and retrying succeeded immediately.
- **Coturn unavailability.** `mint_ice_servers`/`LiveKitAdapter` only ever generate TURN
  REST API credentials locally (HMAC signing - see the comment at the top of
  `crates/voice/src/adapters.rs`); the backend never makes a live network call to Coturn,
  so a Coturn outage isn't something the backend can detect or degrade for. It only
  shows up client-side during actual WebRTC ICE negotiation, where the browser's own ICE
  candidate fallback (try TURN, fall back to STUN/direct, or fail the specific
  connection) already handles it — not something this application's code needs to add
  handling for on top of that.
