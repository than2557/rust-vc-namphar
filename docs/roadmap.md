# Namphar VC — Development Roadmap

Namphar VC is built in eight phases, numbered 0 through 7, each with a concrete deliverable
and acceptance criteria before moving to the next. Phases are intentionally sequential —
each one depends on infrastructure the previous phase established (e.g. voice features
depend on the auth/session model from Phase 1; group voice depends on the signaling
groundwork from Phase 3). This roadmap is the authoritative phase breakdown; architecture
documents elsewhere in `docs/` describe the end-state design each phase is building
toward.

## Phase 0 — Project Initialization

**Goal:** stand up the monorepo skeleton so every later phase has somewhere to land.

- Set up the Cargo + npm monorepo workspace layout (`apps/desktop`, `services/api-server`,
  `crates/*`, `infrastructure/`, `migrations/`, `docs/`) per
  `docs/architecture/overview.md` §6.
- Scaffold the Tauri 2 application shell and the React + TypeScript + Vite + Tailwind
  frontend inside `apps/desktop`, producing a window that at minimum launches and
  renders a placeholder screen.
- Configure linting/formatting for both the Rust workspace (`rustfmt`, `clippy`) and the
  frontend (ESLint/Prettier equivalents), wired into a CI check.
- Write the project `README` (setup/build/run instructions) and a committed
  `.env.example` documenting every configuration key `crates/config` will eventually
  require (per `docs/security/security-model.md` §10), with `.env` itself git-ignored
  from the start.

**Acceptance criteria:**
- `cargo build` succeeds across the whole workspace from a clean checkout.
- The Tauri app launches on both Windows and Linux dev machines and shows the
  placeholder UI.
- CI runs lint/format checks on every push and fails the build on violations.
- `.env.example` exists, `.env` is excluded by `.gitignore`, and no secret value is
  committed anywhere in the repository.

## Phase 1 — Infrastructure & Authentication

**Goal:** a real, persistent backend with working account creation and login.

- Stand up PostgreSQL and wire SQLx migrations for the Identity domain tables
  (`docs/database/erd.md` §1).
- Stand up the Axum `api-server` binary with a `/health` check endpoint.
- Implement `POST /auth/register` and `POST /auth/login` with **Argon2id** password
  hashing (`docs/security/security-model.md` §2).
- Implement the session model: `user_sessions`, access + refresh token issuance
  (`docs/security/security-model.md` §3.1), and `POST /auth/refresh`/`POST
  /auth/logout`/`GET /auth/me`.
- Wire the Tauri shell's secure credential storage (OS keychain) so the desktop client
  persists the refresh token safely (`docs/security/security-model.md` §3.2).
- Build the login/register UI screens in the desktop client, backed by the above API.

**Acceptance criteria:**
- A fresh deployment (via the Phase 0 scaffolding) can register a user, log in, and
  receive a working access/refresh token pair.
- Restarting the desktop app preserves the logged-in session (refresh token read back
  from the OS keychain) without re-prompting for credentials.
- `/health` reflects real database connectivity, not just process liveness.
- Refresh token rotation and revocation (`docs/security/security-model.md` §3.1) are
  implemented and covered by an automated test for the reuse-detection path.

## Phase 2 — Real-time Messaging

**Goal:** working 1:1 chat with persistence, history, and live delivery.

- Implement the WebSocket gateway (`crates/signaling`) with the envelope shape and
  connection lifecycle described in `docs/api/websocket-events.md` and
  `docs/architecture/system-design.md` §5, including authenticated connections and
  heartbeats.
- Implement direct conversations end-to-end: `POST /conversations`,
  `GET /conversations`, message send/fetch (`docs/api/rest-api.md` — Conversations,
  Messages), with keyset-paginated history (`docs/database/erd.md` §8).
- Implement unread counters, typing indicators (`message.typing`), and delivery/read
  receipts (`message.delivered`/`message.read`).
- Implement reconnection and offline sync (`docs/api/websocket-events.md` §7) so a
  client that was briefly disconnected catches up without a full history reload.

**Acceptance criteria:**
- Two logged-in clients can open a direct conversation and exchange messages with
  sub-second real-time delivery over WebSocket while both are online.
- Messages sent while a recipient is offline are present (correctly ordered, correctly
  paginated) when that recipient next connects, with unread counts accurate.
- Deliberately killing a client's network connection and restoring it within the
  configured resume window results in the client catching up via the resume-cursor
  mechanism, not a full re-fetch.
- Typing indicators and read receipts are visible to the other party within the same
  conversation in near real time.

## Phase 3 — P2P Voice

**Goal:** working 1:1 voice calls with no media relay through the backend.

- Implement microphone permission prompts and device selection UI in the desktop
  client.
- Implement the `webrtc.offer`/`webrtc.answer`/`webrtc.ice_candidate` signaling relay in
  `crates/signaling` and the call lifecycle (`crates/voice`:
  `POST /voice/calls`, `/accept`, `/reject`, `/end`) per
  `docs/architecture/voice-architecture.md` §1.
- Deploy and wire **Coturn** for STUN/TURN (`docs/architecture/deployment.md`), and
  confirm calls connect across at least one NAT topology that requires a TURN relay, not
  only on a flat/direct network.
- Implement in-call mute and basic reconnection handling (e.g. a brief network blip
  during an active call does not require re-placing the call from scratch where
  ICE restart can recover it).

**Acceptance criteria:**
- Two desktop clients on different networks (including at least one case behind a
  NAT that requires TURN relay) can place, accept, and hold a 1:1 voice call with
  working bidirectional Opus audio.
- Packet capture/inspection on the backend host during an active call confirms no RTP/
  SRTP media traffic passes through `api-server` — only signaling-sized WebSocket
  traffic.
- Mute/unmute works and is reflected for the local user within one call.
- A short network interruption during a call recovers without both parties needing to
  hang up and redial, where the underlying network loss is recoverable at all.

## Phase 4 — Group Voice (TS3-style persistent channels)

**Goal:** a TeamSpeak-style experience — each server has a standing list of voice channels
that members join and leave freely and see live member presence for, before ever joining,
via LiveKit at the locked 20-participant-per-channel scale.

> **Design note (supersedes the previously planned ad-hoc-room flow):** Phase 4 was
> originally scoped around any user creating a one-off `voice_room` on demand (closer to
> "start a group call"). Per an explicit product decision, it is now scoped around
> **persistent, server-owned voice channels** that always exist in a server's channel
> list — closer to TeamSpeak/Discord than to a meeting-call model. This does not reopen
> ADR-0007 (LiveKit is unchanged as the SFU); it changes the *application-level lifecycle*
> built on top of it. A lightweight ad-hoc group-call flow outside a server is explicitly
> out of scope for this phase and may be revisited later as its own addition.
>
> This also surfaces a pre-existing gap: `docs/database/erd.md` §5 (Administration —
> `servers`, `roles`, `permissions`) was never assigned to a roadmap phase. Persistent
> channels need a `server` to belong to, so this phase introduces the minimum of that
> domain required for a channel list to exist; the full granular RBAC engine (`roles`/
> `permissions`/`role_permissions`/`member_roles`) stays deferred to Phase 6, and Phase 4
> uses a simple owner-only moderation model (`servers.owner_id`) in the meantime.
>
> It also surfaces a second pre-existing gap: `migrations/0003_voice.up.sql` already
> created `voice_rooms`/`voice_room_members` tables early (Phase 0/1 forward-looking
> schema), with a shape (`conversation_id`-scoped, `is_locked`, per-member `role`) that
> matches neither the old ERD nor this redesign. Those two tables are unused dead schema
> today (no Phase 3 code reads/writes them) — Phase 4's first implementation step is a
> corrective migration that drops/replaces them with `voice_channels`/
> `voice_channel_members` per the revised `docs/database/erd.md` §3, not an in-place
> `ALTER TABLE` patch.

- Introduce the minimum `servers`/`server_members` surface needed to host a channel list:
  `POST /servers`, `POST /servers/{server_id}/join`, `GET /servers/{id}` (members +
  channel list). Joining is by `server_id`, not a `slug` — Phase 4 has no invite/discovery
  system at all (see `docs/api/rest-api.md`'s note on `POST /servers/{server_id}/join`),
  so a slug-based lookup would be premature; full per-server roles/permissions, and any
  invite system, are explicitly deferred to Phase 6.
- Redesign `voice_rooms` into persistent `voice_channels` (`docs/database/erd.md` §3):
  channels are created by a server's owner (`POST /servers/{id}/channels`), are always
  server-scoped, and are **never auto-closed when the last member leaves** — a channel
  with zero members stays listed and joinable indefinitely, exactly like a TS3/Discord
  voice channel. `closed_at` now means "explicitly deleted by the owner," not "emptied."
- Implement `POST /voice/channels/{id}/join`, `/leave`, and
  `POST /voice/channels/{id}/token` (`docs/api/rest-api.md` — Voice), with the backend
  minting short-lived LiveKit JWTs per `docs/architecture/voice-architecture.md` §2.3 and
  never exposing the LiveKit API secret to any client.
- Implement live channel presence: joining/leaving/mute-or-speaking-state changes
  broadcast `voice.channel.member_joined`/`member_left`/`member_updated` to **every member
  of the server**, not just participants already in that channel — so the channel list
  itself shows accurate live member avatars per channel before anyone joins, which is the
  core TS3 UX this phase targets.
- Build the TS3-style channel-list UI: a per-server sidebar tree of voice channels, each
  showing its current members (avatar + speaking/mute indicator) live; clicking any
  channel joins it immediately — no ringing/accept step, joining is a one-step action
  gated only by server membership — with a persistent "currently in: #channel-name"
  indicator and mute toggle while connected.
- Implement moderation actions backed by the `SfuAdapter`'s `remove_participant`/
  `close_room` (`docs/architecture/voice-architecture.md` §2.5), gated to the server
  owner for this phase: kicking a participant from a channel, and deleting a channel
  (which force-closes any active LiveKit session for it).
- Explicitly test at the locked participant ceiling, and test the always-listed/
  never-auto-closed channel lifecycle.

**Acceptance criteria:**
- A server owner can create a persistent voice channel that appears in every member's
  channel list immediately, showing 0 members, and it remains listed indefinitely with no
  one in it.
- Any two members of the same server can join the same channel independently (no call
  placed/accepted — joining is a one-step action) and are shown to each other with
  accurate live speaking/mute-state UI in near real time.
- A third member who has not joined that channel still sees, in the channel list alone,
  that the first two members are currently in it — live presence is visible without
  joining.
- Attempting to join a channel already at 20 participants is rejected server-side
  (`422 channel_full`), not merely discouraged client-side.
- **A live test with 20 concurrent participants in one channel** completes without
  server-side token-issuance failures and without unacceptable audio degradation,
  validating the locked participant cap end-to-end rather than only in isolated unit
  tests.
- The server owner can kick a participant from a voice channel and that participant is
  actually removed from the LiveKit session, not just hidden in the UI; the channel
  itself remains listed and joinable afterward.
- Deleting a channel force-closes any active LiveKit session for it and removes it from
  every member's channel list.

## Phase 5 — Complete Messaging Features

**Goal:** round out messaging to a full-featured chat product.

- Implement group chat conversations (beyond the Phase 2 direct-conversation baseline),
  including conversation membership management
  (`GET /conversations/{id}/members`).
- Implement message attachments (`message_attachments`, upload validation per
  `docs/security/security-model.md` §8) and message reactions
  (`POST /messages/{id}/reactions`).
- Implement message edit/delete (`PATCH`/`DELETE /messages/{id}`) with correct
  soft-deletion/tombstone behavior (`docs/database/erd.md` §7).
- Implement message search (within conversations the caller is a member of, respecting
  the same authorization boundary as history fetches).
- Implement the Notifications domain (`notifications`, `notification_preferences`) and
  wire it to the messaging events that should generate a notification (mentions, DMs,
  missed calls).
- Build out profile editing (`PATCH /users/me`, avatar upload) and the public profile
  view (`GET /users/{id}`).

**Acceptance criteria:**
- Group conversations support adding/removing members and sending/receiving messages
  identically to direct conversations from a client UX perspective.
- Attachments upload, display, and are rejected when they fail validation (oversized,
  disallowed type, or MIME/extension mismatch).
- Edited messages show an "edited" indicator; deleted messages render as a tombstone,
  not a hard gap, for all participants who had already seen them.
- Searching within a conversation returns relevant results without exposing any message
  from a conversation the searching user is not a member of.
- Mentions and direct messages generate a notification respecting each recipient's
  `notification_preferences`.

## Phase 6 — Security & Hardening

**Goal:** validate the security model end-to-end before shipping a production build.

- Conduct a focused security review of the full codebase against
  `docs/security/security-model.md`, and a separate authorization review specifically
  targeting permission-check coverage (`docs/security/security-model.md` §9) across every
  mutating endpoint and WS event handler.
- Verify rate limiting (`docs/security/security-model.md` §5) is actually applied to
  every endpoint it is intended to cover, with load-test-style verification, not just
  code inspection.
- Verify input validation and file-upload validation
  (`docs/security/security-model.md` §6, §8) with adversarial test inputs.
- Verify session revocation (`docs/security/security-model.md` §3.1) actually takes
  effect immediately (a revoked session cannot refresh, cannot authenticate a new WS
  connection, and an already-open WS connection tied to it is terminated promptly).
- Verify TLS configuration (`docs/security/security-model.md` §1) actually enforces the
  TLS 1.2 floor / TLS 1.3 preference in the deployed Caddy/Coturn configuration, not just
  in documentation.
- Run a dependency audit (e.g. `cargo audit` and the frontend-equivalent) across the
  full workspace and resolve or explicitly accept-and-document any findings.
- Verify secret management posture (`docs/security/security-model.md` §10): confirm no
  secret is committed anywhere in git history, not only the current tree.
- Implement and test backup/restore procedures for the Postgres data store (a
  self-hosted operator's primary disaster-recovery need).
- Conduct network-failure testing (backend restarts, Postgres/Redis blips, LiveKit/
  Coturn unavailability) and confirm the client degrades predictably (clear
  reconnecting/offline UI state) rather than silently failing or corrupting local state.

**Acceptance criteria:**
- Security and authorization review findings are triaged and either fixed or explicitly
  risk-accepted with rationale recorded.
- Automated tests cover: rate-limit enforcement, reuse-detected refresh-token
  revocation, file-upload rejection paths, and permission-check denial for at least one
  representative mutating action per domain.
- `cargo audit` (and frontend dependency audit) runs clean or has every finding
  explicitly triaged.
- A documented backup is taken and successfully restored into a fresh deployment as a
  rehearsal, not just scripted and left untested.
- Simulated backend/Postgres/Redis/LiveKit/Coturn outages each produce a clear,
  non-corrupting client-side degraded state, verified by manual or automated fault
  injection.

## Phase 7 — Desktop Production Release

**Goal:** ship an installable, auto-updating, documented production build.

- Produce signed (where applicable)/packaged installers for all locked targets: **MSI**
  and **NSIS** on Windows, **AppImage** and **DEB** on Linux.
- Finalize application icons and branding assets across all installer formats and the
  running application (window icon, tray icon, taskbar icon).
- Establish a versioning scheme for releases and wire it consistently across the
  Cargo workspace version, the frontend package version, and installer metadata.
- Implement an auto-update mechanism for the desktop client (update check, download,
  and apply flow, consistent with Tauri's updater capabilities) so operators' users are
  not stuck manually reinstalling for every release.
- Write release documentation: what each installer format is for, how an end user
  installs/updates, and how a self-hosting operator points a freshly installed client at
  their own deployment (the "server onboarding" flow from
  `docs/architecture/deployment.md` §2.2).
- Stand up CI/CD to build, test, and produce release artifacts for every locked
  installer format on tag/release, rather than relying on manual local builds.

**Acceptance criteria:**
- A user on a clean Windows machine can install via either the MSI or the NSIS
  installer and reach a working login screen without missing-dependency errors
  (including WebView2 being present or auto-installed).
- A user on a clean Linux machine can install via either the AppImage or the DEB package
  and reach the same working login screen.
- A released update is detected and can be applied by an already-installed client via
  the auto-update flow without requiring a manual reinstall.
- CI produces all four installer artifacts (MSI, NSIS, AppImage, DEB) from a single
  tagged release build, and release documentation accurately describes the install/
  update/server-onboarding flow a real end user or operator would follow.

---

## Cross-Phase Notes

- **Phases are not strictly waterfall-isolated** — hardening-relevant concerns
  (input validation, permission checks, rate limiting) are expected to be built
  incrementally as each feature lands in Phases 1–5, with Phase 6 serving as a
  dedicated *verification and closing-the-gaps* pass rather than the first time any
  security work happens.
- **The locked technology decisions in `docs/architecture/decisions.md` apply across
  every phase** — no phase is a license to introduce an unlocked alternative to any ADR
  without first recording a superseding ADR.
- **Architecture documents describe the end state each phase builds toward**; where a
  phase's acceptance criteria and an architecture document could be read as being in
  tension, the architecture document is the design intent and the roadmap phase is the
  delivery slice — raise and resolve the discrepancy rather than silently picking one.
