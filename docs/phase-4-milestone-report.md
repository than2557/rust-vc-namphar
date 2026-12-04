# Phase 4 Milestone Report — Persistent Voice Channels (TS3-style)

Scope per `docs/roadmap.md`'s Phase 4 section: persistent, server-owned voice
channels with live pre-join presence, backed by LiveKit, with owner-only
moderation (kick, delete channel). This report checks the implementation
against that section's acceptance criteria and states plainly what was and
wasn't verified, and how.

## What was built

**Backend** (`crates/database`, `crates/voice`, `services/api-server`):
- Corrective migration (`migrations/0007_voice_channels.*`) replacing the
  unused Phase 0/1 `voice_rooms`/`voice_room_members` with `servers`,
  `server_members`, `voice_channels`, `voice_channel_members`.
- `ServerRepository` and `VoiceChannelRepository`.
- `SfuAdapter` trait plus a real `LiveKitAdapter` (JWT minting via
  `livekit-api`'s `AccessToken`, room lifecycle via its `RoomClient`) and an
  `UnconfiguredSfuAdapter` fallback.
- Business logic in `crates/voice/src/lib.rs`: create/list/join server,
  create/delete channel, join/leave/mint-token/kick, `update_member_state`,
  `server_member_ids`.
- REST routes and WS handling (`services/api-server/src/routes/voice.rs`,
  `ws.rs`) — `GET/POST /servers`, `POST /servers/{id}/join`,
  `GET /servers/{id}`, `POST /servers/{id}/channels`,
  `DELETE /voice/channels/{id}`, `/join`, `/leave`, `/token`, `/kick`, plus
  the client-reported `voice.channel.member_updated` WS event for
  mute/speaking state.

**Frontend** (`apps/desktop/src`):
- `stores/serverStore.ts` — servers/channels state, LiveKit `Room` connection
  (mic publish, remote audio playback, active-speaker detection), and the WS
  presence protocol (`voice.channel.*` events).
- `features/voice/ServerRail.tsx`, `ChannelSidebar.tsx`, `VoiceStatusBar.tsx`
  — the server rail, per-server channel list with live member
  avatars/mute/speaking indicators and owner-only create/delete/kick
  controls, and a persistent connection status bar.
- Wired into `features/chat/ChatScreen.tsx` via a DM/server view toggle.

## Acceptance criteria — status

| # | Criterion (`docs/roadmap.md`) | Status | Evidence |
|---|---|---|---|
| 1 | Owner creates a channel; appears in every member's list at 0 members; stays listed indefinitely with no one in it | **Verified** | Live: created "General Voice" in a real server, showed `(0/20)` immediately; also covered by the `leaving_a_channel_does_not_delete_it_even_at_zero_members` integration test |
| 2 | Two members join independently (no ringing), see each other with accurate live speaking/mute UI | **Partially verified** | One-step join confirmed live (click → implicit join, no accept step). Presence (who's in the channel) confirmed live across two real browser sessions. Accurate *speaking/mute* UI was **not** confirmed this session — no real audio connection was achievable in this environment (see Limitations) |
| 3 | A third member who hasn't joined still sees live presence in the channel list alone | **Verified** | Live: `owner1`'s tab, never having joined the channel, updated in real time to show `member1` joining/leaving via WS broadcast, with no page refresh |
| 4 | Joining a channel at the 20-participant cap is rejected server-side (`422 channel_full`) | **Verified (automated)** | Covered by the `joining_a_channel_already_at_the_participant_cap_is_rejected` integration test against a real Postgres DB; not re-exercised over live HTTP this session |
| 5 | A live test with 20 concurrent participants completes without token-issuance failures and without unacceptable audio degradation | **Partially verified** | Token issuance for 20 participants was load-tested live in an earlier session (per the development log). Audio degradation at that scale has **never** been tested — doing so requires real audio connections, which this environment cannot provide |
| 6 | Owner can kick a participant; actually removed from the LiveKit session, not just hidden in UI; channel stays listed | **Verified** | Live: kicked `member1` from `owner1`'s session; member count dropped on both clients in real time; LiveKit's own room-cancel error surfaced correctly on the kicked client; channel remained listed |
| 7 | Deleting a channel force-closes its LiveKit session and removes it from every member's list | **Verified** | Live: deleted the channel as owner; it disappeared from both the owner's and the member's channel list in real time via the WS broadcast, confirmed on both open browser sessions |

## Live verification performed this session

Ran the real stack — Postgres, Redis, a real LiveKit Docker container, and
the actual compiled `api-server` binary — against two real logged-in browser
sessions (`owner1`, `member1`), driving every flow through the actual UI
rather than curl scripts or mocks:

- Register, login, create server, create channel, join-by-server-ID.
- Real-time WS presence propagation between two independent clients.
- Owner-only kick and delete-channel, including the owner-only controls
  correctly *not* appearing for a non-owner.
- The full LiveKit signaling pipeline: REST token mint → LiveKit JWT
  authentication → WebRTC signaling handshake. This succeeded end-to-end
  (confirmed via LiveKit's own `connected to Livekit Server` log line and the
  server issuing a valid room/participant pair) — the pipeline up to the
  actual media (ICE) layer is real and working.

## Bugs found and fixed via this live testing

1. **Frontend infinite-render loop.** A Zustand selector
   (`s.channelsByServer[serverId] ?? []`) returned a fresh array literal on
   every render when the entry was still empty, which made React's
   `useSyncExternalStore` integration think the store changed every render —
   "Maximum update depth exceeded," blank screen. Fixed with a shared
   `EMPTY_CHANNELS` constant (`apps/desktop/src/features/voice/ChannelSidebar.tsx`).
2. **Backend `close_room` 500.** `LiveKitAdapter::close_room` propagated any
   SFU error directly. LiveKit auto-closes a room once its last participant
   leaves, so by the time an owner deletes a channel nobody's currently in,
   the room is often already gone — deleting such a channel returned a hard
   500 instead of succeeding. Fixed to tolerate `not_found` the same way
   `remove_participant` already did (`crates/voice/src/adapters.rs`). This
   was *not* caught by the existing `FakeSfu`-backed integration tests, since
   the fake never returns that error — only live testing against the real
   LiveKit server surfaced it.
3. **Stale membership on unexpected disconnect.** `mint_channel_token`
   registers DB membership (implicit join) before the LiveKit connection
   itself is confirmed. If that connection then fails or drops
   unexpectedly, the DB membership previously stayed behind, leaving a
   phantom "member" in the channel. Reproduced live via this environment's
   own ICE failures; fixed by having both the connect-failure path and the
   `RoomEvent.Disconnected` handler reconcile with a best-effort
   `leaveChannel` call (`apps/desktop/src/stores/serverStore.ts`).

## Known limitations — explicitly not verified

- **Real WebRTC audio.** This sandboxed browser pane has no microphone
  hardware and fails WebRTC ICE/UDP negotiation (`could not establish pc
  connection`). Mic capture, remote audio playback, and the accuracy of the
  speaking/mute indicators under a real connection are **unverified**. The
  app now fails this case gracefully (clear error, no stale state) rather
  than crashing, but real audio has not been heard.
- **Audio quality at the 20-participant cap.** Never tested, as noted above.
- **Speaking-state relay to non-joined viewers.** Already documented as a
  deliberate Phase 4 scope cut in `docs/api/websocket-events.md` §4.6 — there
  is no LiveKit-webhook-based relay, so a viewer who hasn't joined a channel
  won't see live speaking-state changes for its occupants, only
  join/leave/mute changes that go through the WS-native path.

## Automated checks

All green on this branch after the fixes above:
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace` (all unit + integration tests, including the 7
  `crates/voice/tests/channels.rs` tests against a real Postgres DB).
- `npm run typecheck`, `npm run lint`, `npm run build` in `apps/desktop`.

No commits have been made; this report and all the Phase 4 code described
above are currently uncommitted changes on `phase-3-p2p-voice`.
