# Namphar VC — Architecture Overview

## 1. What is Namphar VC

Namphar VC is a self-hosted and cloud-hostable desktop chat and voice communication
platform, drawing on the strengths of Discord (voice-first communities, servers/channels),
Element/Matrix (self-hosting, federation-friendly posture, operator control over data), and
Telegram (fast, lightweight desktop client, simple conversation model). It ships as a native
desktop application built with **Tauri 2**, backed by a **Rust/Axum** service that a team,
a company, or a hosting provider can run on their own infrastructure or consume as a managed
cloud offering.

Namphar VC is not a hosted SaaS product with a single, Anthropic-run backend. It is a
**platform you deploy** — either on your own server ("self-hosted", Mode A) or against a
cloud/tenant-isolated deployment that a provider runs on behalf of multiple customers
("hosted", Mode B). The desktop client is deployment-agnostic: it is configured at runtime
with the URL of whichever backend it should talk to.

## 2. Product Vision

> Give small-to-medium communities and teams a chat + voice platform they fully control,
> that feels as responsive and modern as the mainstream proprietary alternatives, without
> requiring them to hand their conversations, voice data, or identity graph to a third
> party they don't operate themselves.

Concretely, Namphar VC aims to deliver:

- **Real-time direct and group messaging** with delivery/read receipts, typing indicators,
  reactions, attachments, and offline sync.
- **Peer-to-peer voice calls** (1:1) with no media relay through the backend — the
  operator's server never sees or touches call audio.
- **Group voice rooms** (up to 20 concurrent participants) via a Selective Forwarding Unit
  (SFU), with the backend only ever handling signaling and short-lived authorization
  tokens, never raw media.
- **A single codebase deployable in two modes**: a Docker Compose stack an individual or
  small org runs on a VPS or home server (Mode A), or a multi-tenant, horizontally
  scalable deployment behind a configurable API/WS/LiveKit endpoint set, suitable for a
  hosting provider serving many independent "servers"/tenants (Mode B).
- **A native desktop experience** on Windows and Linux (macOS is not a locked target for
  the initial phases but the Tauri architecture does not preclude it later).

## 3. Goals

1. **Operator sovereignty** — anyone can `docker compose up` the entire backend stack and
   own 100% of their data (Postgres database, uploaded files, voice infrastructure).
2. **No media relay through the application backend** — call audio either flows directly
   peer-to-peer (1:1 calls) or through a dedicated, swappable SFU (group calls). The Axum
   backend is a control plane, never a data plane, for voice.
3. **Predictable, boring technology** — a small number of well-understood, production-grade
   building blocks (Postgres, Redis, WebRTC, LiveKit, Coturn, Caddy) rather than bespoke
   infrastructure.
4. **Config-driven deployment** — no hardcoded hostnames or ports anywhere in client or
   server code; every environment (dev, self-hosted, hosted/multi-tenant) is reachable by
   changing configuration only.
5. **A clean path to stronger security guarantees later** — the data model and protocol
   are designed so that end-to-end encryption (E2EE) can be layered in in a future
   version without a schema or protocol rewrite (see
   `docs/security/security-model.md`).
6. **A modular monolith, not a microservice sprawl** — one deployable backend binary
   (`api-server`) composed of clearly separated library crates, which keeps operations
   simple while preserving internal modularity and testability.

## 4. Non-Goals (for the versions covered by this documentation set)

- **End-to-end encryption.** This version of Namphar VC does **not** implement E2EE. Message
  content is readable by the backend operator at rest and in transit (over TLS). This is a
  deliberate, explicit scope decision — not an oversight — and is called out again in
  `docs/security/security-model.md`.
- **Federation between independently operated Namphar VC deployments.** Each deployment
  (self-hosted instance or hosted tenant) is an island; there is no server-to-server
  federation protocol in this phase (unlike Matrix).
  i.e. a user on deployment A cannot message a user on deployment B without both having
  accounts reachable through a single deployment.
- **Mobile clients.** The locked stack targets the Tauri desktop shell only. A future
  mobile client is not precluded by the architecture (the REST/WebSocket API is
  client-agnostic) but is out of scope here.
- **Video calling.** Voice (audio) is the only real-time media type in scope. The WebRTC
  and LiveKit infrastructure could technically carry video in the future, but no video UI,
  bandwidth budget, or SFU video configuration is part of the locked spec.
- **Custom cryptography.** Nowhere in Namphar VC does the project invent its own crypto
  primitives; it relies exclusively on vetted, standard mechanisms (TLS, DTLS-SRTP,
  Argon2id, JWT) provided by established libraries.
- **Horizontal auto-scaling orchestration (Kubernetes, etc.) as a first-class deliverable.**
  Docker Compose is the locked deployment baseline; a Kubernetes/Helm packaging is a
  plausible future extension, not part of this phase.

## 5. High-Level Architecture

```mermaid
flowchart TB
    subgraph Client["Desktop Client (Tauri 2 + React/TS)"]
        UI["React UI\n(Zustand state, Vite build)"]
        TauriCore["Tauri Rust Shell\n(OS keychain, window mgmt,\nnative WebRTC via WebView2/WebKitGTK)"]
        UI <--> TauriCore
    end

    subgraph Backend["Rust Backend (Axum, Tokio) — modular monolith"]
        API["REST API\n/api/v1/*"]
        WS["WebSocket Gateway\n/ws"]
        Core["Domain crates:\nauth, messaging, signaling,\nvoice, database, security"]
        API --> Core
        WS --> Core
    end

    subgraph Data["Stateful Infrastructure"]
        PG[(PostgreSQL)]
        RD[(Redis\n(optional cache/presence))]
    end

    subgraph VoiceInfra["Voice Infrastructure"]
        STUNTURN["Coturn\n(STUN + TURN)"]
        LiveKit["LiveKit SFU\n(group voice, <=20 participants)"]
    end

    subgraph Edge["Edge / Ingress"]
        Caddy["Caddy\n(TLS termination,\nreverse proxy)"]
    end

    Client -- "HTTPS REST" --> Caddy
    Client -- "WSS" --> Caddy
    Client -- "ICE/STUN/TURN,\nDTLS-SRTP media (P2P calls)" --> STUNTURN
    Client -- "WSS signaling only\n(SDP/ICE exchange)" --> Caddy
    Client -. "DTLS-SRTP media\n(group calls)" .-> LiveKit

    Caddy --> API
    Caddy --> WS
    Caddy -- "wss passthrough" --> LiveKit
    Caddy -- "turn passthrough" --> STUNTURN

    Core --> PG
    Core --> RD
    Core -- "generates short-lived\nLiveKit JWT (server-side secret)" --> LiveKit

    Client <-. "direct P2P media,\nno backend relay" .-> Client
```

Key properties visible in this diagram:

- The **Rust backend never sits in the media path**. For 1:1 calls, audio flows directly
  between the two desktop clients once ICE negotiation (via Coturn) completes. For group
  calls, audio flows between each client and the LiveKit SFU — the Axum backend only issues
  signed, short-lived LiveKit access tokens and never proxies audio.
- **Caddy** is the single externally exposed ingress: it terminates TLS, reverse-proxies
  `/api/*` and `/ws` to `api-server`, and passes through to LiveKit's WebSocket/HTTP
  signaling endpoint and (where applicable) to Coturn.
- **Redis is optional** — it accelerates presence lookups and pub/sub fan-out for
  WebSocket delivery across multiple `api-server` instances, but a single-instance
  self-hosted deployment can run without it (presence/fan-out handled in-process).
- **Postgres is the single source of truth** for all durable state: identity, messages,
  conversation membership, voice-call metadata, notifications, and server/role
  administration data (see `docs/database/erd.md`).

## 6. Modular Monorepo Layout

Namphar VC is developed as a single Cargo + npm workspace ("monorepo") so that the desktop
app, the backend service, and shared Rust logic evolve together with atomic, consistent
commits and a single CI pipeline.

```
vc-namphar/
├── apps/
│   └── desktop/                 # Tauri 2 application shell + React/TS frontend
│       ├── src/                 # React/TypeScript source (UI, Zustand stores, Vite config)
│       ├── src-tauri/           # Tauri Rust shell: commands, OS keychain, window mgmt
│       └── tailwind.config.*    # Tailwind CSS configuration
│
├── services/
│   └── api-server/              # The deployable Axum binary (the backend "modular monolith")
│       ├── src/main.rs          # Wires together router, state, and background tasks
│       └── Cargo.toml           # Depends on the crates/* libraries below
│
├── crates/                      # Shared Rust library crates consumed by api-server
│   │                             # (and, where relevant, by apps/desktop's Tauri shell)
│   ├── core/                    # Domain types & orchestration shared across modules
│   ├── config/                  # Typed configuration loading (env vars, .env, config files)
│   ├── auth/                    # Password hashing, JWT issuance/validation, sessions
│   ├── database/                # SQLx pool management, migrations, repository traits
│   ├── messaging/                # Conversation/message domain logic
│   ├── signaling/               # WebSocket envelope handling, WebRTC SDP/ICE relay
│   ├── voice/                   # Call/room lifecycle, LiveKit token minting, SFU adapter
│   ├── protocol/                # Shared wire types: REST DTOs, WS event envelope/enum
│   ├── security/                # Rate limiting, input validation, permission checks
│   └── common/                  # Error types, tracing/logging setup, small utilities
│
├── infrastructure/
│   ├── docker-compose.yml       # Mode A: self-hosted full stack
│   ├── Caddyfile                # Reverse proxy routing (TLS, /api, /ws, livekit, turn)
│   ├── livekit.yaml              # LiveKit server configuration
│   └── coturn/                  # Coturn (turnserver.conf) configuration
│
├── migrations/                  # SQLx migration files (applied to PostgreSQL)
│
└── docs/                        # This documentation set
    ├── architecture/
    ├── database/
    ├── api/
    └── security/
```

Design rationale for this layout:

- **`crates/*` are plain Rust libraries with no network listeners of their own.** This
  keeps the backend a true "modular monolith": one process (`services/api-server`) composed
  of independently testable, independently reviewable modules, rather than a fleet of
  cooperating network services. See `docs/architecture/system-design.md` for per-crate
  responsibilities.
- **`protocol` is the contract crate.** Both the REST DTOs and the WebSocket event envelope
  types live here so that the frontend's generated/hand-written TypeScript types and the
  backend's Rust types can be kept in lockstep and so future native clients can reuse the
  same crate.
- **`apps/desktop` depends on the published REST/WS contract only** — it does not reach
  into backend crates directly (the Tauri Rust shell is a thin host for the webview and OS
  integrations such as the credential keychain, not a copy of backend logic).
- **`infrastructure/` holds everything needed to stand up Mode A (self-hosted)** with a single
  `docker compose up`; Mode B (hosted/cloud) reuses the same container images but is
  deployed with different orchestration/config outside this repository (see
  `docs/architecture/deployment.md`).

## 7. Where to Go Next

| Topic | Document |
|---|---|
| Layered system design, crate responsibilities, data flows | `docs/architecture/system-design.md` |
| P2P and group voice design in depth | `docs/architecture/voice-architecture.md` |
| Self-hosted and hosted deployment topologies | `docs/architecture/deployment.md` |
| Database schema (ERD) | `docs/database/erd.md` |
| REST API reference | `docs/api/rest-api.md` |
| WebSocket protocol reference | `docs/api/websocket-events.md` |
| Security model | `docs/security/security-model.md` |
| Locked technology decisions (ADRs) | `docs/architecture/decisions.md` |
| Phased roadmap | `docs/roadmap.md` |
