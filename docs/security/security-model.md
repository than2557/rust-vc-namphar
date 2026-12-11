# Namphar VC — Security Model

This document describes Namphar VC's security architecture as currently locked in: the
transport, authentication, session, storage, and input-handling mechanisms the backend
and client implement, and an explicit statement of what is and is not covered (notably,
end-to-end encryption).

## 1. Transport Security

- **HTTPS for REST, WSS for WebSocket** — there is no unencrypted HTTP/WS path exposed
  publicly in either deployment mode. Caddy terminates TLS for all externally reachable
  HTTP(S)/WS(S) traffic (see `docs/architecture/deployment.md`).
- **TLS 1.2 minimum, TLS 1.3 preferred, pinned explicitly in config — not left to the
  software's own default.** `infrastructure/caddy/Caddyfile` sets `tls { protocols
  tls1.2 tls1.3 }` on the externally reachable site; live-verified against a real Caddy
  instance (`openssl s_client`): TLS 1.1 is refused with a `protocol_version` alert,
  TLS 1.2 and TLS 1.3 both complete the handshake. Coturn's TURNS listener
  (`infrastructure/coturn/turnserver.conf`) sets `tlsv1_1` — live-verified against
  `coturn/coturn:4.19.2` that every directive in the file is recognized (no "Bad
  configuration format" warnings). This is coturn 4.19.2's closest available floor to
  "1.2": its minimum-version flags are an escalating ladder (`tlsv1` → 1.0, `tlsv1_1` →
  1.1, `no-tlsv1_2` → 1.3) with no rung for "exactly 1.2" — the next one up,
  `no-tlsv1_2`, would exclude TLS 1.2 entirely, which is stricter than this policy
  intends (TLS 1.2 clients must still work). TURNS itself only comes up once an
  operator supplies a real `cert`/`pkey` (not provided in this repo — see the comment
  in `turnserver.conf`); until then only the plain (non-TLS) TURN listener is active.
  TLS 1.3 is negotiated automatically by both whenever client and server support it —
  this is a floor, not a target; operators are expected to keep Caddy/Coturn versions
  current rather than pin to the floor indefinitely.
- **DTLS-SRTP for media.** All WebRTC audio — both P2P (1:1) and SFU-relayed (group
  voice) — is encrypted and authenticated via the mandatory WebRTC DTLS-SRTP handshake
  (see `docs/architecture/voice-architecture.md`). Coturn, acting purely as a TURN relay
  when needed, forwards SRTP ciphertext without the ability to decrypt it; LiveKit
  terminates and re-encrypts per-leg as part of normal SFU operation but still requires
  DTLS-SRTP on every client leg — there is no plaintext-media code path anywhere in the
  system.

## 2. Password Storage

- **Argon2id** is the only password hashing algorithm used, via a well-maintained Rust
  implementation (the `argon2` crate), with parameters (memory cost, iteration count,
  parallelism) chosen to target a deliberate per-hash cost on the server's expected
  hardware and reviewed periodically as hardware costs change (Phase 6 "security review"
  explicitly revisits these parameters, see `docs/roadmap.md`).
- Passwords are never logged, never included in any error payload, and never
  round-tripped to the client in any response.
- The hash (not the password) is what is stored in `users.password_hash`; a password
  change invalidates nothing else by itself, but the UI offers a "log out other
  sessions" action (backed by `POST /auth/logout {"all_devices": true}`) which an
  operator's UX should prompt alongside a successful password change.

## 3. Token Model

### 3.1 Access + refresh tokens

- **Access tokens** are short-lived JWTs (minutes-scale lifetime — `expires_in` in the
  `POST /auth/login`/`POST /auth/refresh` response, see `docs/api/rest-api.md`), signed
  with a server-held secret (`JWT_ACCESS_SECRET`), carrying the minimum claims needed to
  authorize a request (`user_id`, `session_id`, expiry) — never permissions/roles baked
  into the token itself, since those can change between issuance and expiry and must
  always be checked server-side at request time against current data (§7).
- **Refresh tokens** are longer-lived, used solely to obtain new access tokens via
  `POST /auth/refresh`, and are **rotated on every use**: each refresh both issues a new
  refresh token and invalidates the one just presented (the corresponding
  `user_sessions` row's hashed value is replaced). The server stores only a hash of the
  refresh token (never the raw value) in `user_sessions.refresh_token_hash`, mirroring the
  password-hashing posture — a database read alone cannot be used to impersonate a
  session.
- **Reuse detection.** Because refresh tokens are rotated, presenting an
  already-rotated-away (i.e. previously used, now-stale) refresh token is treated as a
  signal of possible token theft: the server revokes the session tied to that token
  rather than merely rejecting the one request, and the legitimate user is forced to
  re-authenticate. This bounds the blast radius of a leaked refresh token to the window
  before its first reuse-driven rotation, rather than its full nominal lifetime.
  Implementation: `user_sessions.rotate()` keeps rotation a single-row update (no
  separate lineage/family table), but each rotation also stashes the hash it just
  replaced in `user_sessions.previous_refresh_token_hash`. A refresh request whose
  presented token doesn't match any session's *current* hash is checked against this
  "previous hash" column; a hit means the token was valid once but has since been
  superseded — i.e. reuse — and the matching session is revoked immediately.
- **Session revocation.** `user_sessions.revoked_at` provides explicit, queryable
  revocation independent of expiry — `POST /auth/logout` and the reuse-detection path
  above both revoke by setting this column, and every REST request (the `AuthUser`
  extractor, `services/api-server/src/extractors.rs`) and WS connection (handshake and
  already-open sockets, `services/api-server/src/routes/ws.rs`) consult it: an
  unexpired-but-revoked access token is rejected exactly like an expired one, and an
  already-open WS connection tied to a just-revoked session is force-closed promptly
  (`namphar_vc_signaling::ConnectionRegistry::disconnect_session`/`disconnect_user`), not
  left to linger until it naturally expires. `POST /auth/logout` accepts an
  `{"all_devices": bool}` body: when `true`, every active session for the account is
  revoked (log out everywhere), not just the caller's own. There is no per-device
  revocation endpoint today (see `docs/api/rest-api.md`'s Devices section) — only
  single-session or all-devices.

### 3.2 Secure local credential storage

- The desktop client never stores the refresh token (or any long-lived credential) in
  plain local storage, a plain file, or an unencrypted SQLite/IndexedDB store reachable
  by the webview's own JS context.
- Instead, the **Tauri Rust shell stores it in the operating system's native credential
  store** — Windows Credential Manager on Windows, the Secret Service API (e.g.
  GNOME Keyring/KWallet) on Linux — via Tauri's secure-storage plugin surface, exposed to
  the frontend only as an opaque "get current token"/"clear credentials" command, never
  as a raw value the JS layer persists itself.
- The in-memory access token (short-lived, held only for the process's lifetime) is kept
  in frontend memory (a Zustand store) and is acceptable to hold there precisely because
  of its short expiry and because it is never the credential used to obtain a *new*
  session — that property belongs only to the keychain-stored refresh token.

## 4. WebSocket Authorization

- A WebSocket connection is authenticated using the same JWT verification path as REST
  (`crates/auth`), at connection time (see `docs/api/websocket-events.md` §1) — there is
  no separate, weaker WS-specific auth mechanism.
- Authorization is **re-checked per event**, not assumed from the fact that the socket is
  authenticated: every inbound frame that references a `conversation_id`/`room_id`/
  `call_id` is checked against the sender's actual membership/permissions for that
  specific resource before the server relays or persists anything derived from it (see
  `docs/api/websocket-events.md` §5). A compromised or buggy client cannot, for example,
  cause the server to relay a `webrtc.offer` to a call it is not part of, or broadcast a
  `message.typing` event into a conversation it has left.
- Long-lived sockets are subject to the same token-expiry boundary as REST — an access
  token expiring mid-connection results in the server rejecting further authorization
  checks against it (driving the client to refresh and reconnect/re-auth, §1 of the WS
  doc), rather than a socket being authenticated indefinitely once opened.

## 5. Rate Limiting

Rate limiting lives in `crates/security::rate_limit` as an in-process, `governor`-backed
keyed limiter (`RateLimit`/`RateLimiters`), held in `AppState` and checked inline at the
top of each handler body — not Axum middleware — matching this codebase's existing
convention of inline authorization/business-rule checks (permission checks, membership
checks, etc.) rather than a `tower::Layer`. Applied at two granularities:

- **Per-IP**, to blunt unauthenticated-endpoint abuse regardless of account targeting:
  `POST /auth/register` (5/hour), `POST /auth/login` (20/minute).
- **Per-account**, to bound the damage of a compromised or malicious client against
  authenticated endpoints — `POST /conversations/{id}/messages` (10/second),
  `POST /voice/calls` (5/minute), `POST /voice/channels/{channel_id}/token`
  (20/minute) — and to blunt credential-stuffing against a specific account's login
  attempts even when distributed across many source IPs: `POST /auth/login` is also
  checked per-account (10/minute, keyed by the attempted `username_or_email`),
  independent of the per-IP check above.

Rate-limited responses use `429` with `code: "rate_limited"` (see
`docs/api/rest-api.md`) and always carry a `Retry-After` header (seconds) so
well-behaved clients can back off rather than hot-loop retries.

This is in-memory per process: adequate for a single-instance Mode A (self-hosted)
deployment (`docs/architecture/deployment.md`), but a multi-instance Mode B deployment
would need a shared backend (Redis) to enforce limits consistently across instances —
`crates/config::redis_url` is read but not yet wired to anything, so that's a known
limitation, not an oversight.

## 6. Input Validation

- All REST request bodies are deserialized into strongly typed Rust structs (`serde`)
  with explicit validation (length bounds on text fields — e.g.
  `namphar_vc_users::MAX_DISPLAY_NAME_LEN`/`MAX_BIO_LEN`, format/non-empty checks on
  fields like `username`/`email`/message `body`, enum-constrained fields like
  `conversations.kind` or `calls.status`) — malformed or out-of-bounds input is rejected
  with `422 validation_error` before it reaches persistence. There is no centralized
  validation helper crate: each domain crate (`crates/auth`, `crates/users`,
  `crates/messaging`, etc.) validates its own request shapes inline, next to the business
  logic it guards, verified in Phase 6's adversarial-input pass (oversized fields,
  empty/whitespace-only bodies, malformed JSON, and SQL-injection/script-payload strings
  all rejected or safely stored as inert text — never executed or interpolated, since
  every query goes through `sqlx`'s compile-time-checked parameterized queries; see §7).
- WebSocket payloads are validated against the same envelope and per-event-type schemas
  (see `docs/api/websocket-events.md` §5) rather than trusted as opaque JSON.

## 7. SQL Injection Prevention

- **All database access goes through SQLx's compile-time-checked query macros**
  (`sqlx::query!`, `sqlx::query_as!`) inside `crates/database`. These macros verify, at
  `cargo build` time against the actual Postgres schema (via SQLx's offline/online query
  metadata), that every query's SQL is syntactically valid and that its parameter and
  result types match the schema — this is a stronger guarantee than "we remembered to
  use parameterized queries," because a query that doesn't type-check simply fails to
  compile.
- **No other crate constructs raw SQL.** Domain crates (`messaging`, `voice`, `auth`,
  administration logic) call repository functions exposed by `crates/database`; they
  never interpolate user input into a query string themselves. This is enforced by
  architecture/code-review convention (only `crates/database` depends on `sqlx`'s
  query-building surface directly) rather than by a runtime check, and is explicitly
  revisited in Phase 6's security review.
- Combined with parameterized binding (which SQLx uses unconditionally — there is no
  "unsafe string-concatenation" query path in the macro API at all), this removes
  classic SQL injection as a realistic vulnerability class for this codebase rather than
  merely mitigating it.

## 8. File Upload Validation

Message attachments (and avatar uploads) are validated before being persisted or served:

- **Size caps** enforced both at the reverse-proxy layer (Caddy request body limits) and
  application layer (a `413 payload_too_large` response, see
  `docs/api/rest-api.md`), so an oversized upload is rejected cheaply rather than fully
  buffered first.
- **MIME/content sniffing**, not a trust of the client-supplied `Content-Type` or file
  extension alone — the backend inspects actual file bytes (magic-number sniffing) to
  confirm a file is what it claims to be before storing it or deriving
  `message_attachments.mime_type`.
- **Extension/MIME allow-listing** — only an explicit allow-list of attachment types
  (common image, audio, video, and document types relevant to a chat product) is
  accepted; arbitrary executable or script-like content types are rejected outright.
- **Stored attachments are served from a non-executable path/content-disposition
  posture** (served with `Content-Disposition` and MIME headers that prevent a browser/
  webview from executing an uploaded file as script, and from a storage location/
  filename scheme that does not preserve attacker-chosen paths), to close the common
  "upload a disguised HTML/SVG/script file, then get a victim to open the direct URL"
  class of attack.

## 9. Server-Side Permission Checks

- **No client-asserted role or permission claim is ever trusted.** There is no generic
  `roles`/`role_permissions`/`member_roles` RBAC engine — that was explicitly deferred
  (`docs/roadmap.md` Phase 4's note) since nothing in this app needs more than a small,
  fixed set of ownership/membership distinctions per domain. Instead, every mutating
  action checks the specific relationship it actually depends on, inline in the handler
  or the domain crate function it calls, against current database state at request time:
  message edit/delete checks authorship (`crates/messaging`), conversation member
  add/remove checks the caller's own `owner`/`admin` role on that conversation
  (`crates/messaging`), voice-channel create/delete/kick checks `servers.owner_id`
  (`crates/voice`), and so on. A Phase 6 authorization-coverage audit (see
  `docs/roadmap.md` Phase 6) went through every mutating REST route and WS event handler
  against this model and found the checks correctly applied throughout; the one real gap
  it surfaced was unrelated to authorization itself — session revocation not being
  consulted by the token-verification path, §3.1 above — and has been fixed.
- This is re-implemented per transport, not shared through one helper: a REST handler and
  a WebSocket-frame handler performing the "same" logical action (e.g. the WS
  `voice.channel.member_updated` event vs. the REST voice endpoints) each re-check
  against live data independently. Functionally equivalent, but worth knowing if you're
  looking for a single choke point to audit — there isn't one; audit each domain crate.
- JWT access tokens deliberately carry identity claims only (not permission claims) for
  this reason — a check always consults live database state, so a membership/ownership
  change mid-session takes effect on the very next action, not only after the holder's
  token happens to expire.

## 10. Secret Management

- All secrets — database credentials, `JWT_ACCESS_SECRET`/`JWT_REFRESH_SECRET`,
  `LIVEKIT_API_KEY`/`LIVEKIT_API_SECRET`, `TURN_SHARED_SECRET` — are supplied via
  **environment variables**, conventionally populated from a local **`.env` file** that
  is **never committed to version control** (a `.gitignore` entry excludes `.env`; a
  committed `.env.example` documents the required keys with placeholder/empty values,
  per Phase 0 of the roadmap).
- `crates/config` is the single place that reads these environment variables (§ see
  `docs/architecture/system-design.md`); no other crate calls `std::env` directly, which
  both prevents accidental secret leakage into logs scattered across the codebase and
  makes it possible to audit "everything the process reads from the environment" in one
  file.
- Secrets are never logged. `tracing` subscriber setup in `crates/common` is configured
  to avoid logging full request/response bodies for auth endpoints and to redact
  Authorization headers in any HTTP access logging middleware.
- The LiveKit API secret in particular never leaves the backend process boundary — it is
  used only to *sign* short-lived tokens server-side (see
  `docs/architecture/voice-architecture.md` §2.3); it is never serialized into any
  response the client receives.
- In Mode B (hosted/multi-tenant) deployments, secret management may be upgraded to a
  dedicated secrets manager/vault product by the hosting operator; the application layer
  is agnostic to this because it only ever reads resolved environment variables through
  `crates/config`, regardless of what injected them.
- **Verified against git history, not just the current tree** (Phase 6): `git log
  --all --diff-filter=A -- .env` confirms `.env` has never been committed at any point
  in this repository's history, and a full-history scan with `gitleaks` found no real
  secret. It did flag 5 matches in `docs/api/rest-api.md` (the example `access_token`/
  `refresh_token` values in the auth endpoint docs) — these are truncated,
  obviously-illustrative placeholders (`"eyJhbGciOiJFZDI1NTE5In0..."`, cut off with a
  literal `...`), not a real token, confirmed and kept non-JWT-shaped going forward to
  stop tripping entropy-based scanners on a false positive.

## 11. Explicitly Out of Scope: End-to-End Encryption

**This version of Namphar VC does not provide end-to-end encryption (E2EE).** This is a
deliberate, stated scope boundary, not an oversight, and should not be assumed or implied
by any marketing/UX copy without this caveat:

- Message bodies, attachments, and call signaling metadata are encrypted **in transit**
  (TLS/WSS, DTLS-SRTP for media) and are protected at rest only to the extent the
  operator's Postgres/filesystem deployment is itself secured (disk encryption, access
  controls, backup handling — operator responsibility, not something this
  application-layer architecture provides).
- **The server operator can access plaintext message content.** Anyone with legitimate
  database access to a Namphar VC deployment (the self-hosting operator, or the hosting
  provider in Mode B) can, in principle, read message bodies stored in the `messages`
  table. There is no client-side encryption layer that would prevent this. Call *audio*
  itself is not persisted and is protected by DTLS-SRTP in transit regardless (the
  operator's server is never in the P2P media path at all, and LiveKit — while operated
  by the same party — does not record group-call audio by default in this
  architecture), but **message content is not end-to-end encrypted** in this version.
- **The data model and protocol are intentionally designed so E2EE can be added later
  without a full redesign**, specifically:
  - `devices.public_key` (see `docs/database/erd.md` §1) already exists as a
    per-device key-material slot, unused today, so a future design does not need a
    schema migration touching unrelated tables to introduce device key registration.
  - The WebSocket envelope's `payload` field (§2 of `docs/api/websocket-events.md`) is an
    opaque JSON object per event type — a future E2EE scheme could define an encrypted
    payload variant for `message.created` (ciphertext + key-exchange metadata) without
    changing the envelope shape, routing logic, or any other event type.
  - `crates/messaging` already treats `messages.body` as an opaque string it persists and
    relays, not a field it parses/transforms server-side (no server-side text processing
    such as link unfurling is implied by the current design that would be defeated by
    ciphertext) — so swapping "plaintext body" for "ciphertext body + per-recipient
    wrapped keys" is additive to the storage shape, not a rearchitecture of how messages
    flow through `crates/messaging`/`crates/signaling`.
  - The separation between REST (message creation, a natural place to deliver
    sender-encrypted ciphertext) and WebSocket (fan-out, a natural place to relay that
    ciphertext opaquely) already matches the shape a real E2EE design would want.
- Until such a design is built and documented, **no component of Namphar VC should be
  described to end users as end-to-end encrypted.**

## 12. No Custom Cryptography

Namphar VC does not implement, and must not in future phases introduce, any custom-designed
cryptographic primitive, mode, or protocol. Every cryptographic mechanism used — TLS,
DTLS-SRTP, Argon2id, JWT signing — is provided by established, widely reviewed libraries
and standards, used according to their documented, conventional usage patterns. Any
future work (including a prospective E2EE design per §11) is expected to be built on
existing, vetted primitives and protocols (e.g. standard AEAD ciphers, established
key-exchange/ratchet constructions) rather than inventing new cryptographic schemes —
this is a standing architectural constraint, consistent with the "no silently replaced
locked decisions" posture in `docs/architecture/decisions.md`.

## 13. Dependency Audit

Phase 6 runs `cargo audit` (Rust workspace, via the RustSec advisory database) and
`npm audit` (`apps/desktop`, the frontend) and resolves or explicitly accepts every
finding — this section is that record, to be re-checked each time the audit is re-run
rather than left to silently go stale.

- **Frontend (`npm audit`):** 0 vulnerabilities across 275 dependencies (prod + dev +
  optional + peer). Nothing to accept.
- **Backend (`cargo audit`):** at last run, 3 actual vulnerabilities (not just
  maintenance warnings), all in `serde_json` 1.0.154 (RUSTSEC-2026-0649, -0650,
  -0659) — resolved by `cargo update -p serde_json` (→ 1.0.157). Also found and fixed:
  `ecdsa`, `serde`, `serde_core`, and `serde_derive` were pinned to yanked versions in
  `Cargo.lock` (publisher-pulled releases, not necessarily vulnerable, but not meant to
  be depended on) — resolved by `cargo update` for each.
- **Accepted (unmaintained, no fix available):**
  - `chrono` 0.4.45 (RUSTSEC-2026-0543) — transitive via `livekit-api`/`pbjson-types`
    (the LiveKit Rust SDK), not a direct dependency this project can swap out
    unilaterally.
  - `zbus_names`/`zvariant`/`zvariant_derive` (RUSTSEC-2026-0371/-0370/-0372) —
    transitive via `zbus` ← `keyring`'s Linux secret-service backend ← `tauri-plugin-
    notification`/`tauri-plugin-single-instance`. Linux-only D-Bus integration code;
    inert on the Windows/macOS builds this project currently targets. All four are
    "unmaintained" advisories, not known vulnerabilities — accepted until the upstream
    Tauri plugins move off `zbus` or a maintained fork appears.
