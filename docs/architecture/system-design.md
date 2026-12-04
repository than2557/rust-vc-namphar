# Namphar VC — System Design

This document describes Namphar VC's four architectural layers, the responsibilities of
each Rust crate and service, and the end-to-end data flows for the two most
architecturally significant operations: sending a message and placing a call.

## 1. The Four Layers

```mermaid
flowchart TD
    L1["Layer 1 — Desktop Client\nTauri 2 shell + React/TypeScript UI"]
    L2["Layer 2 — Rust Backend\n(modular monolith, Axum on Tokio)"]
    L3["Layer 3 — Voice Infrastructure\n(WebRTC P2P, Coturn, LiveKit SFU)"]
    L4["Layer 4 — Hosting\n(Docker Compose, Caddy, PostgreSQL, Redis)"]

    L1 -->|REST + WebSocket over HTTPS/WSS| L2
    L1 -->|ICE/STUN/TURN, DTLS-SRTP media| L3
    L2 -->|signaling only: SDP/ICE relay,\nLiveKit JWT issuance| L3
    L2 -->|SQL, migrations| L4
    L4 -->|TLS termination, routing| L1
    L4 -->|container orchestration| L2
    L4 -->|container orchestration| L3
```

### Layer 1 — Desktop Client

A Tauri 2 application. The UI is a React + TypeScript single-page app built with Vite,
styled with Tailwind CSS, and holding client state in Zustand stores. The Tauri Rust shell
(`apps/desktop/src-tauri`) is deliberately thin: it hosts the OS webview, exposes a small
set of native "commands" to the frontend (secure credential storage via the OS keychain,
window/tray management, OS media-device enumeration where needed), and otherwise gets out
of the way. All chat/voice protocol logic lives in the web frontend and the backend, not
duplicated into the Tauri shell, so the client stays portable and the protocol surface
stays single-sourced.

### Layer 2 — Rust Backend (modular monolith)

A single deployable binary, `services/api-server`, built on **Axum** (HTTP/WebSocket
routing) over the **Tokio** async runtime. It is a *modular monolith*: one OS process,
one deployable artifact, one horizontal scaling unit — but internally composed of narrow,
independently testable library crates under `crates/*`, each owning one concern (auth,
messaging, voice orchestration, etc.). This gives most of the maintainability benefit of
service decomposition without the operational cost of running and coordinating many
independent network services for what is, for the target deployment sizes (self-hosted
communities, small-to-mid hosted tenants), a moderate-traffic workload.

### Layer 3 — Voice Infrastructure

Two independent voice paths, chosen per call type:

- **1:1 calls** use direct **WebRTC P2P** media, with **Coturn** providing STUN/TURN for
  NAT traversal. The Rust backend only relays SDP offers/answers and ICE candidates over
  the existing WebSocket connection — no audio ever touches `api-server`.
- **Group calls (voice rooms)** use **LiveKit**, a dedicated SFU, as the media server.
  The Rust backend's only involvement is authorizing participants by minting short-lived
  LiveKit JWT access tokens; LiveKit handles all media forwarding.

Full detail in `docs/architecture/voice-architecture.md`.

### Layer 4 — Hosting

**PostgreSQL** is the durable system of record. **Redis** is an optional accelerator for
presence and cross-instance pub/sub. **Caddy** is the single TLS-terminating reverse proxy
and ingress point for both self-hosted (Mode A) and hosted (Mode B) deployments. **Docker
Compose** is the locked baseline orchestration mechanism for Mode A. Full detail in
`docs/architecture/deployment.md`.

## 2. Backend Crate Responsibilities

The backend is organized as a Cargo workspace. `services/api-server` is the only crate
that produces a binary; everything under `crates/` is a library consumed by it (and, for
`protocol`, potentially by other clients in the future).

### `crates/core`

The domain orchestration layer. Defines high-level domain services (e.g. `MessageService`,
`CallService`, `ConversationService`) that compose repositories from `database`, enforce
business rules that span more than one table/aggregate, and emit domain events that
`signaling` turns into WebSocket broadcasts. `core` depends on `database`, `security`,
`protocol`, and `common`, but never on `auth` or `voice` internals directly — it calls
them through narrow trait interfaces so each module stays substitutable and unit-testable
in isolation.

### `crates/config`

Typed, fail-fast application configuration. Loads from environment variables and `.env`
files (via `dotenvy` + `serde`-derived config structs), validates required values at
startup (database URL, JWT signing secret, LiveKit API key/secret, public API/WS base
URLs, Coturn shared secret), and exposes a single `AppConfig` struct that every other
crate receives by reference. No crate reads `std::env` directly outside this crate — this
is what makes "no hardcoded URLs" (a Mode B requirement) enforceable by code review rather
than convention alone.

### `crates/auth`

Password hashing and verification (Argon2id), JWT access/refresh token issuance and
verification, session bookkeeping (device-bound sessions, revocation), and the Axum
extractors/middleware that turn an incoming `Authorization: Bearer` header or WebSocket
auth frame into an authenticated `UserId`/`SessionId` available to handlers. Owns the
token-rotation policy described in `docs/security/security-model.md`.

### `crates/database`

All SQLx setup: connection pool construction, migration embedding/running at startup, and
repository structs/traits that wrap compile-time-checked SQLx queries (`sqlx::query!` /
`query_as!`) for every table in `docs/database/erd.md`. This is the only crate permitted
to contain raw SQL. Every other crate talks to Postgres exclusively through repository
traits exposed here, which is what makes SQL-injection prevention and query review
tractable (see `docs/security/security-model.md`).

### `crates/messaging`

Conversation and message domain logic: creating direct/group conversations, posting
messages, edits/deletes, reactions, delivery/read receipts, typing-indicator debouncing,
unread-counter maintenance, and keyset-paginated history retrieval. Depends on `database`
for persistence and emits domain events consumed by `signaling` for real-time fan-out.

### `crates/signaling`

Owns the WebSocket gateway: connection lifecycle (handshake auth, heartbeat, graceful and
abnormal disconnect), the event envelope (`event_id`, `event_type`, `sender_id`,
`timestamp`, `payload`, optional `conversation_id`/`room_id`), per-connection
subscription bookkeeping (which conversations/rooms a socket should receive events for),
and relaying of WebRTC SDP/ICE payloads between the two peers of a 1:1 call. It does not
decide *what* an event means (that's `messaging`/`voice`/`core`); it decides *how* events
reach the right open sockets, including cross-instance fan-out via Redis pub/sub when
more than one `api-server` instance is running.

### `crates/voice`

Call and voice-room lifecycle: initiating/accepting/rejecting/ending 1:1 calls,
creating/joining/leaving group voice rooms, enforcing the 20-participant room cap, and
minting short-lived LiveKit JWT access tokens scoped to a single room and participant
identity. Holds the `SfuAdapter` trait (see `docs/architecture/voice-architecture.md`)
behind which the concrete LiveKit client implementation sits, so the SFU can be swapped
later without touching call-control logic elsewhere in the backend.

### `crates/protocol`

The wire-contract crate: REST request/response DTOs and the WebSocket event envelope and
per-event payload enum, all `serde`-(de)serializable. Shared by `api-server`'s handlers so
that the documented shapes in `docs/api/rest-api.md` and `docs/api/websocket-events.md`
are generated from (or at minimum verified against) one canonical Rust definition rather
than hand-duplicated in docs and handlers independently.

### `crates/security`

Cross-cutting security mechanisms that apply regardless of domain: rate-limiting
middleware (per-IP and per-account), request body/input validation helpers, file-upload
validation (MIME sniffing, size caps, extension allow-lists) for message attachments, and
the permission-check helpers used by `messaging`/`voice`/administration code to enforce
role/permission checks server-side before mutating state (never trusting a client-supplied
role claim).

### `crates/common`

Small, dependency-light shared utilities: the application-wide error type and its mapping
to HTTP status codes / WS `connection.error` payloads, `tracing` subscriber setup, ID
generation (UUID v7 for time-sortable primary keys), and time/clock helpers.

### `services/api-server`

The composition root. `main.rs` loads `config::AppConfig`, builds the Postgres pool and
(optionally) the Redis client, constructs the Axum `Router` by mounting the REST routes
(`/api/v1/*`) and the WebSocket route (`/ws`), wires each crate's state into Axum's
`State` extractor, starts background tasks (session/token cleanup, presence expiry), and
serves the router over Tokio's HTTP server. It contains no domain logic of its own.

### `apps/desktop`

The Tauri 2 + React/TypeScript client. Talks to `api-server` exclusively over the
documented REST and WebSocket contracts; never links against backend Rust crates. The
Tauri shell additionally exposes: secure token storage (OS keychain, see
`docs/security/security-model.md`), and native WebRTC capability through the OS webview
(WebView2 on Windows, WebKitGTK on Linux) for both P2P and LiveKit voice connections.

## 3. Data Flow: Sending a Message

```mermaid
sequenceDiagram
    participant A as Client A (sender)
    participant WS as signaling (WS gateway)
    participant MSG as messaging (domain)
    participant DB as database (Postgres)
    participant R as Redis (pub/sub, optional)
    participant B as Client B (recipient, same or other api-server instance)

    A->>WS: POST /api/v1/conversations/{id}/messages\n(REST, over HTTPS via Caddy)
    WS->>MSG: create_message(conversation_id, author, body, attachments?)
    MSG->>MSG: validate membership + permissions
    MSG->>DB: INSERT INTO messages (...) RETURNING *
    DB-->>MSG: persisted Message row
    MSG->>MSG: update unread counters, conversation.last_message_at
    MSG-->>WS: emit domain event MessageCreated
    WS-->>A: 201 Created (REST response body = created message)
    WS->>R: publish message.created to conversation:{id} channel (if multi-instance)
    R-->>WS: fan out to subscriber instances
    WS->>B: WS push: {event_type: "message.created", payload: {...}}
    B-->>WS: (later) POST /messages/{id}/reactions or receipt ack
    WS->>MSG: record delivery receipt
    MSG->>DB: UPSERT message_receipts
    MSG-->>WS: emit MessageDelivered
    WS->>A: WS push: {event_type: "message.delivered", ...}
```

Notes:

- The **write path is REST**, not WebSocket — a client sends `POST
  /conversations/{id}/messages` over HTTPS. This keeps message creation retryable/
  idempotent-friendly (ordinary HTTP semantics, clear success/failure per request) while
  **real-time fan-out to other connected clients is WebSocket-only**, via the
  `message.created` event.
- Delivery and read receipts are two separate events (`message.delivered`,
  `message.read`) so clients can distinguish "reached a device" from "seen by a human."
- When more than one `api-server` instance is running behind Caddy (hosted/Mode B at
  scale), Redis pub/sub is what lets an event authored against one instance's database
  connection reach a WebSocket held open by a different instance. In a single-instance
  self-hosted deployment, fan-out happens in-process and Redis is not required.

## 4. Data Flow: Placing a Call

This flow covers a 1:1 P2P call; the group-voice-room flow (LiveKit token issuance/join)
is covered in detail in `docs/architecture/voice-architecture.md`.

```mermaid
sequenceDiagram
    participant A as Caller (Client A)
    participant WS as signaling / voice (backend)
    participant DB as database
    participant B as Callee (Client B)
    participant Turn as Coturn (STUN/TURN)

    A->>WS: POST /api/v1/voice/calls {callee_id}
    WS->>DB: INSERT INTO calls (status='ringing')
    WS-->>A: 201 Created {call_id}
    WS->>B: WS push: call.incoming {call_id, caller_id}
    B->>WS: POST /api/v1/voice/calls/{call_id}/accept
    WS->>DB: UPDATE calls SET status='accepted'
    WS->>A: WS push: call.accepted {call_id}

    Note over A,B: Both clients now create an RTCPeerConnection\nand gather ICE candidates (using Coturn for STUN/TURN)

    A->>WS: WS: webrtc.offer {call_id, sdp}
    WS->>B: relay webrtc.offer (no modification, no storage of media)
    B->>WS: WS: webrtc.answer {call_id, sdp}
    WS->>A: relay webrtc.answer
    A->>WS: WS: webrtc.ice_candidate {call_id, candidate}
    WS->>B: relay webrtc.ice_candidate
    B->>WS: WS: webrtc.ice_candidate {call_id, candidate}
    WS->>A: relay webrtc.ice_candidate

    A-->>Turn: STUN binding requests / TURN allocate (as needed)
    B-->>Turn: STUN binding requests / TURN allocate (as needed)

    Note over A,B: DTLS-SRTP handshake directly between A and B\n(or relayed through Coturn TURN if direct/NAT-reflexive\npaths fail) — Opus-encoded audio flows peer-to-peer.\nThe Rust backend is not in this media path at all.

    A->>WS: POST /api/v1/voice/calls/{call_id}/end
    WS->>DB: UPDATE calls SET status='ended', ended_at=now()
    WS->>B: WS push: call.ended {call_id}
```

Key architectural point: everything the backend touches in this flow is **control plane**
— call-state rows in Postgres and opaque SDP/ICE blobs it relays byte-for-byte over an
already-authenticated WebSocket connection. The backend parses the envelope
(`event_type`, `sender_id`, `call_id`) to route the payload to the correct peer, but it
does not need to (and does not) understand or terminate the WebRTC session itself.

## 5. WebSocket Connection Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Connecting
    Connecting --> Authenticating: TCP + TLS upgrade to WS completes
    Authenticating --> Authenticated: valid access token in\nfirst frame / query param / header
    Authenticating --> Rejected: missing/invalid/expired token
    Rejected --> [*]
    Authenticated --> Active: server sends connection.established\n(includes session info, resumed subscriptions)
    Active --> Active: heartbeat ping/pong every N seconds\n(connection.heartbeat)
    Active --> Reconnecting: network drop / heartbeat timeout\n/ server restart
    Active --> Closing: client sends close frame\n(explicit logout / app quit)
    Reconnecting --> Authenticating: client reconnects with\nsame or refreshed access token
    Reconnecting --> [*]: give up after backoff budget exhausted\n(client surfaces "offline" state)
    Closing --> [*]
```

Lifecycle details:

1. **Connection + auth.** The client opens a WSS connection to `/ws` through Caddy. The
   current access token (the same short-lived JWT used for REST calls) is presented on
   connect. The server validates it using the same `auth` crate logic as REST middleware;
   an invalid/expired token closes the socket with a `connection.error` frame and a policy
   close code rather than silently dropping it.
2. **Established.** On success the server replies with `connection.established`, which
   includes enough state (e.g. last-seen event cursor, active call/room membership) for
   the client to reconcile rather than assume a blank slate.
3. **Heartbeat.** The server (or client, depending on final tuning) emits periodic
   `connection.heartbeat` frames; a missed heartbeat budget triggers server-side cleanup
   of the connection's presence/subscription state and prompts the client to reconnect.
4. **Presence.** Successful connection establishment triggers a `presence.online`
   broadcast to relevant peers (conversation members, server members); clean or
   timed-out disconnection triggers `presence.offline`.
5. **Reconnection & offline sync.** On reconnect, the client supplies the last event
   cursor/timestamp it successfully processed; the server replays missed
   `message.created`/`message.updated`/`message.deleted`/receipt events for conversations
   the client is a member of (bounded, keyset-paginated catch-up) rather than requiring a
   full history reload. This is what "offline sync" (Phase 2 of the roadmap) refers to.
6. **Idempotency on retry.** Because reconnection can cause a client to resend an
   in-flight WS-originated action (e.g. a typing event, or a retried REST POST during a
   flaky connection), event IDs and, for REST writes, natural keys/idempotency
   considerations are used so retries don't double-create state. See
   `docs/api/websocket-events.md` for the specific idempotency notes per event type.
7. **Multi-device.** A single user may hold several simultaneous WS connections (one per
   device/session, consistent with `user_sessions`/`devices` in the data model). Fan-out
   targets all of a user's active sessions, not just one.
