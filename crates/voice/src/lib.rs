//! Group voice room authorization and LiveKit access-token minting.
//!
//! **Status: not yet implemented.** Built in Phase 4 (see `docs/roadmap.md`).
//! The backend will generate short-lived LiveKit JWT access tokens here and
//! never expose `LIVEKIT_API_SECRET` to the desktop client; the SFU itself
//! is accessed only through an adapter trait so it can be swapped later
//! (see `docs/architecture/voice-architecture.md`).

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("group voice is not yet implemented (Phase 4)")]
    NotImplemented,
}

/// Adapter boundary for the SFU backing group voice rooms, so LiveKit can be
/// swapped for another SFU later without touching call sites. No
/// implementation yet - see module docs.
pub trait SfuAdapter {
    type Error;

    fn mint_room_token(&self, room_name: &str, identity: &str) -> Result<String, Self::Error>;
}
