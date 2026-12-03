# RustTalk — Voice Architecture

RustTalk supports two distinct voice call topologies, chosen based on participant count.
Both share the principle that **the Rust backend is never in the media path** — it only
ever handles signaling, authorization, and lifecycle bookkeeping.

| | 1:1 Calls | Group Voice Rooms |
|---|---|---|
| Topology | Peer-to-peer (WebRTC) | SFU (LiveKit) |
| Participant cap | 2 | 20 |
| Media path | Direct between the two clients (optionally relayed through Coturn TURN) | Each client ⇄ LiveKit SFU |
| Backend's role | Relay SDP/ICE over WebSocket only | Issue short-lived LiveKit JWTs; track room membership |
| NAT traversal | STUN + TURN (Coturn) | Handled by LiveKit's own ICE/TURN stack (can also front with Coturn) |
| Codec | Opus | Opus |
| Encryption in transit | DTLS-SRTP | DTLS-SRTP (LiveKit-managed) |

## 1. P2P Voice (1:1 Calls)

### 1.1 Why P2P for direct calls

For a two-party call, routing media through any server — even one the operator fully
controls — adds latency, bandwidth cost, and a single point of failure for no real
benefit. WebRTC's native design goal is exactly this case: two browsers/webviews that
can usually reach each other directly (or via one TURN relay hop when direct connectivity
is blocked by NAT/firewall) negotiate a secure media session themselves. RustTalk uses
this directly: **the backend is a signaling relay only.**

### 1.2 Components

- **WebRTC** (`RTCPeerConnection`) running inside the OS webview that hosts the Tauri
  frontend (WebView2 on Windows, WebKitGTK/WebKit on Linux) — see §3 for audio-pipeline
  detail.
- **STUN** — used first by each client to discover its server-reflexive (public) address
  and port, so ICE can attempt a direct (or NAT-hairpinned) path between the two peers
  without any relay.
- **TURN**, provided by **Coturn** — used as a fallback relay when direct/STUN-assisted
  connectivity fails (symmetric NATs, restrictive corporate firewalls). Coturn is
  operated by the same party that runs the backend (it is part of the Docker Compose
  stack in Mode A, or a dedicated TURN deployment in Mode B) but it only ever relays
  already-DTLS-SRTP-encrypted media packets — it cannot decrypt or inspect call content.
- **DTLS-SRTP** — the mandatory WebRTC transport security: a DTLS handshake between the
  two peers derives SRTP keys, so audio packets are encrypted and authenticated
  end-to-end between the two call participants (and, if relayed, remain encrypted through
  the TURN relay — Coturn forwards ciphertext blindly).
- **Opus** — the audio codec, chosen (implicitly, as WebRTC's mandatory-to-implement
  audio codec) for its low-latency, variable-bitrate voice performance across a wide
  range of network conditions.
- **The Rust signaling relay** (`crates/signaling`, exposed over the existing
  authenticated `/ws` connection) — exchanges only **SDP offers/answers and ICE
  candidates** between the two call participants. No audio, no SRTP keys, nothing beyond
  session-description text passes through `api-server`.

### 1.3 Call signaling sequence

```mermaid
sequenceDiagram
    participant A as Client A
    participant S as Rust Backend (signaling + voice crates)
    participant B as Client B
    participant Turn as Coturn

    A->>S: POST /voice/calls {callee_id}
    S->>B: WS call.incoming
    B->>S: POST /voice/calls/{id}/accept
    S->>A: WS call.accepted

    A->>A: createOffer() + setLocalDescription()
    A->>S: WS webrtc.offer {call_id, sdp}
    S->>B: relay webrtc.offer
    B->>B: setRemoteDescription() + createAnswer()
    B->>S: WS webrtc.answer {call_id, sdp}
    S->>A: relay webrtc.answer

    par ICE gathering (both sides, concurrently)
        A->>Turn: STUN binding request
        Turn-->>A: reflexive address
        A->>S: WS webrtc.ice_candidate (repeated)
        S->>B: relay webrtc.ice_candidate
    and
        B->>Turn: STUN binding request
        Turn-->>B: reflexive address
        B->>S: WS webrtc.ice_candidate (repeated)
        S->>A: relay webrtc.ice_candidate
    end

    Note over A,B: ICE connectivity checks select best candidate pair\n(direct, or via Coturn TURN relay if needed)
    Note over A,B: DTLS handshake -> SRTP keys derived\nOpus audio flows peer-to-peer, backend uninvolved
```

### 1.4 Signaling-only guarantee

This is an architectural invariant, not just a description of the current
implementation: `crates/signaling` and `crates/voice` must never gain a code path that
decodes, stores, forwards, or transcodes actual RTP/SRTP media for 1:1 calls. The backend
handlers for `webrtc.offer`/`webrtc.answer`/`webrtc.ice_candidate` treat the `sdp`/
`candidate` fields as opaque strings to validate for size/shape and route to the correct
peer by `call_id` — never to parse for media purposes.

## 2. Group Voice (Voice Rooms via LiveKit SFU)

### 2.1 Why an SFU for group calls

Full-mesh P2P does not scale past a handful of participants (each peer would need N-1
simultaneous outbound encodes). RustTalk instead uses **LiveKit**, an open-source SFU, for
any voice room with more than two participants. Every client sends one encoded Opus
stream up to LiveKit and receives one stream per other active speaker back down — LiveKit
does the fan-out, not the Rust backend and not the clients themselves.

### 2.2 Participant cap

Voice rooms are capped at **20 concurrent participants**. This cap is enforced
server-side in `crates/voice` (a `POST /voice/rooms/{room_id}/join` request is rejected
once the room's member count reaches 20) — it is not merely a UI suggestion in the
client. The cap exists to bound both the LiveKit resource footprint per room and, more
importantly, realistic voice-UX legibility (active-speaker UI, per-participant mute
controls) at the target deployment scale (Phase 4 explicitly tests this ceiling, see
`docs/roadmap.md`).

### 2.3 The backend never sees the LiveKit API secret

LiveKit's own access control model uses a server API key/secret pair to *sign* JWT
access tokens; anyone holding a valid signed token can join the room/permissions it
grants, but the API secret itself is never transmitted to clients. RustTalk's division of
responsibility:

- The LiveKit **API key + secret** live only in the Rust backend's configuration
  (`crates/config`, sourced from environment variables / `.env`, see
  `docs/security/security-model.md`) and are used only inside `crates/voice` to sign
  tokens with the `livekit-api` server SDK (or an equivalent JWT-construction routine
  following LiveKit's token spec).
- The **desktop client never holds the secret** and never talks to the LiveKit server
  API directly for authorization. It calls `POST /api/v1/voice/rooms/{room_id}/token` on
  the Rust backend, which:
  1. Verifies the caller is authenticated and is (or is allowed to become) a member of
     `room_id` (server-side permission check — never trusting a client-asserted role).
  2. Mints a LiveKit access token scoped to that specific room name and participant
     identity, with an explicit **short expiry** (on the order of tens of seconds to a
     few minutes — just long enough to complete the LiveKit connection handshake) and
     only the grants the participant needs (`roomJoin`, `canPublish`, `canSubscribe`, and
     `canPublish: false` / publish-disabled variants for any future "listen only" mode).
  3. Returns that token to the client in the REST response.
- The client then connects directly to the **LiveKit WebSocket/HTTP endpoint** (reached
  through Caddy's passthrough routing, see `docs/architecture/deployment.md`) using the
  LiveKit client SDK, presenting the short-lived token. From this point, media flows
  between the client and LiveKit directly; the Rust backend is not involved again until
  the client later calls `leave`/the room lifecycle changes.

```mermaid
sequenceDiagram
    participant C as Client
    participant BE as Rust Backend (crates/voice)
    participant LK as LiveKit SFU

    C->>BE: POST /voice/rooms {name}
    BE->>BE: create voice_room row, assign creator as owner
    BE-->>C: 201 {room_id}

    C->>BE: POST /voice/rooms/{room_id}/token
    BE->>BE: authz check: can this user join this room?
    BE->>BE: mint short-lived LiveKit JWT\n(signed with server-only API secret,\nscoped to room_id + participant identity)
    BE-->>C: 200 {token, livekit_ws_url}

    C->>LK: Connect (WSS) with token
    LK->>LK: verify token signature + room grants
    LK-->>C: Connected, joined room
    Note over C,LK: Opus audio published/subscribed via SFU.\nRust backend not in this media path.
    LK-->>BE: webhook/event: participant joined (optional,\nused to reconcile voice_room_members)
    BE-->>C: WS push: voice.room.joined / voice.member.updated (to other members)

    C->>BE: POST /voice/rooms/{room_id}/leave
    BE->>BE: update voice_room_members, decrement count
    BE-->>C: WS push: voice.room.left (to other members)
```

### 2.4 SFU adapter interface (swappable SFU)

Because LiveKit is a locked choice today (ADR-0007) but SFU technology is an area that
evolves, `crates/voice` isolates all LiveKit-specific calls behind a narrow trait:

```rust
/// Implemented once today by a LiveKit-backed adapter; any future SFU
/// swap only needs a new implementation of this trait, not changes to
/// call-control logic, REST handlers, or the WS event surface.
#[async_trait]
pub trait SfuAdapter: Send + Sync {
    /// Mint a short-lived access token scoped to one room + participant.
    async fn mint_room_token(
        &self,
        room: &RoomName,
        participant: &ParticipantIdentity,
        grants: ParticipantGrants,
        ttl: Duration,
    ) -> Result<SfuToken, VoiceError>;

    /// Ensure a room exists on the SFU side (idempotent) and return its
    /// SFU-facing connection URL (e.g. for clients to dial into).
    async fn ensure_room(&self, room: &RoomName) -> Result<SfuRoomHandle, VoiceError>;

    /// Forcibly remove a participant (used for moderation/kick).
    async fn remove_participant(
        &self,
        room: &RoomName,
        participant: &ParticipantIdentity,
    ) -> Result<(), VoiceError>;

    /// Tear down a room (e.g. last member left, or admin force-close).
    async fn close_room(&self, room: &RoomName) -> Result<(), VoiceError>;
}
```

`crates/voice`'s REST/WS handlers, the 20-participant cap enforcement, and
`voice_rooms`/`voice_room_members` persistence all depend on `dyn SfuAdapter`, never on
the concrete LiveKit client type. Swapping SFUs later (e.g. to a self-built or different
open-source SFU) means writing a new adapter implementation and changing one dependency
wire-up in `services/api-server`'s composition root — no change to the database schema,
REST contract, or WebSocket event surface is implied by an SFU swap.

### 2.5 Moderation hooks

`remove_participant` and `close_room` back the moderation actions exposed to room
owners/permitted roles (kick from voice room, force-close an empty/abandoned room) that
Phase 4 of the roadmap calls out; these are server-enforced (the backend calls the SFU
adapter after its own permission check — a client cannot ask LiveKit directly to remove
another participant).

## 3. Audio Pipeline Notes

### 3.1 Default: native WebView WebRTC

Both P2P and SFU voice rely on **WebRTC's built-in audio pipeline exposed by the OS
webview** that Tauri hosts:

- **Windows** — WebView2 (Chromium-based), which ships a full, actively maintained
  WebRTC implementation including Opus encode/decode, echo cancellation, noise
  suppression, and automatic gain control, accessed from the frontend exactly as it would
  be from a Chromium browser tab (`navigator.mediaDevices.getUserMedia`,
  `RTCPeerConnection`, LiveKit's JS/TS client SDK).
- **Linux** — WebKitGTK, which bundles its own WebRTC stack (also Chromium/GStreamer
  lineage depending on distribution) and similarly exposes the standard web APIs.

This is the **locked default for the phases covered by this spec**: reuse the webview's
own, already-hardened WebRTC stack rather than building a native audio pipeline from
scratch. It minimizes the amount of platform-specific native audio code RustTalk must
own and maintain, at the cost of being bound to whatever WebRTC feature set/quality each
webview engine ships.

### 3.2 Why not CPAL first

**CPAL** (a cross-platform Rust audio I/O library) is explicitly **not** part of the
initial audio pipeline. It is **evaluated later only if** the webview-native WebRTC path
proves insufficient — for example, if finer-grained control over device selection,
custom DSP (custom noise suppression tuning, echo cancellation tuning beyond what the
webview exposes), or a path to a non-WebRTC native calling mode is needed. Introducing a
native Rust audio stack prematurely would mean re-implementing jitter buffering, codec
negotiation, and echo cancellation that the webview already provides for free — a cost
this architecture defers until a concrete requirement demands it (tracked as a possible
future ADR, not a locked decision today; see `docs/architecture/decisions.md`).

### 3.3 Linux device backends

On Linux, the actual audio device I/O underneath the webview's WebRTC stack goes through
whichever system audio server is present: **PipeWire** (the modern default on current
major distributions, typically with PulseAudio-compatible and JACK-compatible shims) or
**PulseAudio**/**ALSA** directly on older or minimal systems. RustTalk does not write its
own ALSA/PipeWire bindings in the phases covered here — device enumeration and routing
are handled by the webview engine and the underlying OS audio stack, consistent with
§3.1/§3.2. The Tauri shell may still need a thin native helper to enumerate
human-readable device names for a device-selection UI where the webview's own device
labels are insufficiently descriptive (a Phase 3 UX detail), but this is a convenience
layer, not a parallel audio pipeline.

### 3.4 Codec

**Opus** is used uniformly for both call types (it is WebRTC's mandatory voice codec and
LiveKit's default audio codec), which keeps audio handling consistent across the P2P and
SFU code paths and avoids needing transcoding anywhere in the system.
