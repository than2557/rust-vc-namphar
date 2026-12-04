# Namphar VC — Architecture Decision Records (ADR Log)

This document records the locked technology decisions for Namphar VC, one ADR per
technology choice. These decisions were made deliberately and are treated as **locked for
the scope of this architecture**: they must not be silently replaced, swapped, or
second-guessed mid-implementation by any contributor or agent working on this codebase.
A locked decision may only be revisited by writing a new ADR here that explicitly
supersedes the old one, with Context/Decision/Consequences of its own — never by simply
introducing a different library/technology in code without updating this record first.

Status legend: **Accepted** (locked, currently in force). None of the ADRs below are
`Proposed`, `Deprecated`, or `Superseded` as of this writing.

---

## ADR-0001: Tauri 2 for the Desktop Shell

**Status:** Accepted

**Context.** Namphar VC needs a native desktop application for Windows and Linux that can
host a rich, modern UI (React/TypeScript), integrate with OS-level facilities (secure
credential storage, window/tray management, native WebRTC via the OS webview), and ship
as reasonably small, reasonably fast-starting installers (MSI/NSIS on Windows, AppImage/
DEB on Linux). The realistic alternatives were Electron (bundles a full Chromium +
Node.js runtime per app) or a from-scratch native UI per platform (far higher
development cost, no shared UI codebase).

**Decision.** Use **Tauri 2** as the desktop application shell: a Rust host process
driving the OS's native webview (WebView2 on Windows, WebKitGTK on Linux), with the UI
implemented in web technology and a thin Rust "backend-for-the-frontend" layer exposing
native capabilities (OS keychain access, window management) as Tauri commands.

**Consequences.**
- Smaller installers and lower idle resource usage than Electron, because Tauri does not
  bundle its own browser engine — it uses the OS-provided one.
- The OS webview becomes a dependency: WebView2 must be present/installable on Windows,
  and WebKitGTK version differences across Linux distributions are a real
  compatibility surface the project must track.
- Reusing the OS webview's WebRTC implementation (rather than building a native audio/
  media stack) is a direct enabler of the voice architecture's default audio pipeline
  (see `docs/architecture/voice-architecture.md` §3) — this ADR and that design choice
  are linked.
- Native capability access (keychain, etc.) goes through Tauri's command/plugin system
  rather than ad hoc Node-style native modules, which is a smaller, more auditable
  surface than Electron's broader native API footprint.

---

## ADR-0002: Rust as the Core Language

**Status:** Accepted

**Context.** The backend needs to be fast, memory-safe, and able to handle many
concurrent connections (REST + long-lived WebSockets) efficiently under a single-process,
modular-monolith deployment model (see `docs/architecture/system-design.md`). The desktop
shell also benefits from sharing a language/toolchain with the backend where native code
is required (Tauri's host process).

**Decision.** Use **Rust** as the implementation language for the entire backend
(`services/api-server` and all `crates/*`) and for the Tauri desktop shell's native
layer.

**Consequences.**
- Memory safety and the absence of a garbage collector give predictable latency under
  concurrent WebSocket load, important for a chat/voice product's real-time guarantees.
- A single language across backend and desktop-shell layers lets `crates/protocol`'s
  types be shared/mirrored consistently and lets contributors move between those layers
  without a language-context switch.
- Rust's compile-time guarantees are directly leveraged elsewhere in this architecture —
  notably SQLx's compile-time-checked queries (ADR-0005) and the strongly typed
  WebSocket/REST envelope definitions in `crates/protocol`.
- Trade-off: a steeper contributor onboarding curve than a dynamically-typed or
  GC'd-language backend, accepted deliberately for the reliability and performance
  properties above.

---

## ADR-0003: React + TypeScript for the Frontend

**Status:** Accepted

**Context.** The desktop client's UI (chat views, voice-room UI, settings, server/
conversation navigation) needs a productive, strongly-typed, widely supported UI
framework that a broad pool of contributors can work in, with good tooling for the
kind of real-time, stateful UI a chat/voice app requires.

**Decision.** Use **React** with **TypeScript** for all frontend UI code in
`apps/desktop`, built with **Vite**, styled with **Tailwind CSS**, with client-side
state managed by **Zustand**.

**Consequences.**
- TypeScript gives static typing across the frontend, which — combined with
  `crates/protocol`'s shared wire-contract definitions — keeps REST/WS payload shapes
  consistent between backend and frontend with far fewer integration bugs than an
  untyped JS frontend.
- Vite's fast dev-server/HMR loop keeps iteration speed high during development, and its
  production build output is what gets embedded into the Tauri webview bundle.
- Zustand was chosen over heavier state-management options (Redux, MobX) for its small
  API surface and low boilerplate, appropriate for a single-app (not a large
  multi-team) frontend codebase.
- Tailwind CSS gives a consistent, utility-first styling approach that scales well
  across many small UI components (message bubbles, voice tiles, settings panels)
  without an accumulating bespoke CSS file.

---

## ADR-0004: Axum as the Backend Web Framework

**Status:** Accepted

**Context.** The backend needs an async HTTP + WebSocket framework on top of Tokio that
supports a modular-monolith composition style (many library crates mounted into one
router), strong middleware ergonomics (auth extractors, rate limiting), and good
long-term maintenance backing within the Rust async ecosystem.

**Decision.** Use **Axum** (built on `tower`/`hyper`, running on the **Tokio** async
runtime) as the single HTTP/WebSocket framework for `services/api-server`.

**Consequences.**
- Axum's extractor model (`State`, custom auth extractors) maps cleanly onto this
  project's "one composition root, many library crates" structure (see
  `docs/architecture/system-design.md`) — each crate can expose its own
  `Router`-producing function that `api-server`'s `main.rs` merges.
  to keep the composition root itself logic-free.
- `tower` middleware (rate limiting, tracing, compression) composes with Axum without
  framework-specific glue, which keeps `crates/security`'s cross-cutting concerns
  implementable as ordinary middleware.
- Axum's native WebSocket upgrade support is what `crates/signaling` is built directly
  on top of, rather than needing a separate WS library/framework alongside the REST
  framework.
- Tokio as the async runtime is implied by and locked alongside this choice — no other
  async runtime is introduced anywhere in the backend.

---

## ADR-0005: PostgreSQL + SQLx for Persistence

**Status:** Accepted

**Context.** Namphar VC needs a durable, relational system of record capable of modeling
the relatively complex, highly relational domain in `docs/database/erd.md` (identity,
messaging, voice, notifications, administration/RBAC), with strong consistency
guarantees, mature operational tooling, and a path to compile-time query safety from
Rust.

**Decision.** Use **PostgreSQL** as the sole system of record, accessed exclusively
through **SQLx** using its compile-time-checked query macros
(`sqlx::query!`/`query_as!`), confined to `crates/database`.

**Consequences.**
- Strong relational integrity (foreign keys, unique/partial indexes, transactions)
  fits the domain model directly — RBAC joins, keyset-paginated message history, and
  tenant-isolation filtering (Mode B) all lean on standard relational features rather
  than application-level joins.
- SQLx's compile-time checking (ADR-linked to the SQL-injection-prevention posture in
  `docs/security/security-model.md`) means a schema/query mismatch is a build failure,
  not a runtime surprise — at the cost of needing a reachable database (or SQLx's
  offline query-metadata cache) at build time in CI.
- No ORM is used; repository functions in `crates/database` hand-write queries, trading
  a small amount of boilerplate for full control over the exact SQL executed (important
  for the keyset-pagination query shapes in `docs/database/erd.md` §8).
- Redis (optional) is deliberately *not* a system of record — it is a cache/pub-sub
  accelerator only, so a Redis outage degrades cross-instance fan-out latency but never
  risks data loss, since nothing durable is written there (see
  `docs/architecture/system-design.md`).

---

## ADR-0006: WebRTC P2P for 1:1 Calls

**Status:** Accepted

**Context.** For exactly two participants, routing audio through any server adds
latency and operator bandwidth cost without a corresponding benefit — the two endpoints
can, in the common case, reach each other directly.

**Decision.** Use standard **WebRTC** peer-to-peer connections (via the OS webview's
built-in implementation, per ADR-0001) for all 1:1 voice calls, with the Rust backend
acting only as a signaling relay for SDP/ICE (see
`docs/architecture/voice-architecture.md` §1).

**Consequences.**
- Lowest possible latency and zero backend media-bandwidth cost for the most common call
  shape (1:1).
- The backend gains an architectural invariant it must preserve: `crates/signaling` and
  `crates/voice` must never grow a code path that decodes or relays actual media for
  this call type (enforced by design/review, not by a runtime guard alone).
- NAT traversal reliability for P2P depends on STUN/TURN being correctly provisioned
  (ADR-0008) — without a working TURN fallback, some fraction of real-world network
  topologies (symmetric NAT, restrictive firewalls) would fail to connect at all.

---

## ADR-0007: LiveKit SFU for Group Voice

**Status:** Accepted

**Context.** Full-mesh P2P does not scale to the targeted group-voice-room size (up to
20 participants); a selective forwarding unit is needed, and building one from scratch is
a large, specialized undertaking (jitter buffering, simulcast/forwarding logic, scaling)
out of proportion to this project's scope.

**Decision.** Use **LiveKit**, an open-source SFU, for all group voice rooms, with the
Rust backend issuing short-lived, narrowly scoped LiveKit access tokens and never
handling group-call media itself (see `docs/architecture/voice-architecture.md` §2).

**Consequences.**
- The project inherits a mature, actively maintained SFU rather than building and
  operating one, at the cost of an operational dependency (operators must run/maintain a
  LiveKit deployment alongside the rest of the stack, per
  `docs/architecture/deployment.md`).
- The LiveKit API secret is a new category of sensitive secret the backend must manage
  carefully (§10 of `docs/security/security-model.md`) — it is equivalent in sensitivity
  to a signing key, since anyone holding it could mint arbitrary room-join tokens.
- To avoid a hard, pervasive dependency on LiveKit's specific API shape, all LiveKit
  interaction is isolated behind the `SfuAdapter` trait in `crates/voice` (see
  `docs/architecture/voice-architecture.md` §2.4) — this ADR locks LiveKit as *today's*
  SFU choice, not as an unchangeable one; a future SFU swap is an adapter
  implementation change, not a violation of this ADR, provided it is itself recorded as
  a new ADR superseding this one if/when it happens.

---

## ADR-0008: Coturn for TURN/STUN

**Status:** Accepted

**Context.** WebRTC P2P calls (ADR-0006) need STUN for NAT-reflexive address discovery
and TURN as a relay fallback when direct connectivity cannot be established. This needs
to be an operator-run, self-hostable component consistent with Namphar VC's self-hosting
goal (see `docs/architecture/overview.md`).

**Decision.** Use **Coturn**, a mature open-source STUN/TURN server implementation, as
the locked NAT-traversal component, deployed as its own container alongside the rest of
the Mode A stack (and as a fleet/managed equivalent in Mode B).

**Consequences.**
- Coturn is well-understood, widely deployed infrastructure (used by many other
  real-time communication products), reducing the risk associated with NAT traversal —
  a notoriously fiddly part of any WebRTC deployment — relative to a custom
  implementation.
- Requires exposing a UDP/TCP port range (STUN/TURN ports plus a relay port range) which
  cannot be proxied the way HTTP(S)/WS traffic through Caddy can — this directly shapes
  the deployment topology in `docs/architecture/deployment.md` (Coturn is one of the few
  components reachable directly from the public internet rather than only via Caddy).
- A shared secret (`TURN_SHARED_SECRET`) is used for Coturn's time-limited credential
  mechanism, keeping TURN credentials short-lived and per-session rather than static,
  consistent with this project's broader short-lived-credential posture (ADR-0005's
  sibling security doc, `docs/security/security-model.md`).

---

## ADR-0009: Docker Compose + Caddy for Deployment

**Status:** Accepted

**Context.** The self-hosting goal (Mode A) requires a deployment mechanism simple
enough for a single operator to run on one machine with minimal orchestration
expertise, while still supporting TLS termination, reverse proxying, and multiple
cooperating services (api-server, Postgres, Redis, LiveKit, Coturn).

**Decision.** Use **Docker Compose** as the locked baseline orchestration mechanism for
Mode A self-hosted deployments, with **Caddy** as the single TLS-terminating reverse
proxy / ingress point for all HTTP(S)/WS(S) traffic (see
`docs/architecture/deployment.md`).

**Consequences.**
- A single `docker compose up` (plus a populated `.env`) stands up the entire backend
  stack, which is the simplest operationally-viable path to "operator sovereignty"
  (see `docs/architecture/overview.md` Goal 1).
- Caddy's automatic HTTPS (ACME) removes the most common self-hosting pain point —
  manual TLS certificate management — for Mode A operators pointing a domain at their
  own box.
- Docker Compose does not, by itself, provide multi-host orchestration/auto-scaling;
  Mode B (hosted, at scale) is explicitly allowed to run the *same container images*
  under different orchestration (load-balanced replicas, managed Postgres/Redis) without
  this being a violation of this ADR — this ADR locks Compose as the **self-hosted
  reference deployment mechanism**, not as the only way the images may ever be run (see
  `docs/architecture/deployment.md` §2).
- Ports/services that cannot be HTTP-reverse-proxied (LiveKit's RTC media ports,
  Coturn's STUN/TURN ports) are published directly from their containers/host firewall
  rather than routed through Caddy, which this ADR's Compose topology must account for
  explicitly rather than assuming "everything goes through the proxy."

---

## Locked Decisions — Change Policy

Every ADR above is **Accepted** and **locked** for the scope of this architecture. In
particular:

- No contributor or automated agent working on this codebase may introduce a different
  desktop framework, language, frontend framework, backend framework, database, P2P
  media approach, SFU, TURN server, or deployment mechanism than the ones recorded here
  without first adding a new ADR to this document that explicitly supersedes the
  relevant entry (new Context/Decision/Consequences, and the superseded ADR's Status
  updated to `Superseded by ADR-00NN`).
- A locked decision being inconvenient in a specific implementation moment (e.g. "it
  would be easier to just call the LiveKit API directly from a REST handler instead of
  through `SfuAdapter`") is not sufficient grounds to deviate from it silently — raise it
  as a proposed ADR change instead.
- This log is expected to grow over time (e.g. a future ADR for an E2EE design, per
  `docs/security/security-model.md` §11, or a future ADR superseding ADR-0007 if the SFU
  is ever swapped) — new entries are additive; existing accepted entries are not edited
  in place to reflect a changed decision, only marked superseded and pointed at the
  entry that replaces them.
