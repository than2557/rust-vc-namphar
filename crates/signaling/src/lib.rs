//! WebRTC signaling relay for 1:1 P2P calls (SDP offer/answer, ICE candidate
//! exchange over the authenticated WebSocket connection).
//!
//! **Status: not yet implemented.** Built in Phase 3 (see `docs/roadmap.md`).
//! The wire shapes these handlers will relay already exist in
//! `rusttalk_protocol::ws::EventType` (`webrtc.offer`, `webrtc.answer`,
//! `webrtc.ice_candidate`); this crate adds the authorization and relay
//! logic around them. Per the locked architecture, this crate only ever
//! relays signaling messages and must never proxy call media itself.

#[derive(Debug, thiserror::Error)]
pub enum SignalingError {
    #[error("P2P call signaling is not yet implemented (Phase 3)")]
    NotImplemented,
}
