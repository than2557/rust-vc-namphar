//! Concrete [`SfuAdapter`] implementations.
//!
//! [`LiveKitAdapter`] is the real one (ADR-0007), using the official
//! `livekit-api` server SDK for both JWT minting (`access_token`) and room
//! management (`services::room`) — see
//! `docs/architecture/voice-architecture.md` §2.4/§2.6. [`UnconfiguredSfuAdapter`]
//! lets the server boot and keep serving every non-SFU route even when no
//! LiveKit deployment is configured, mirroring `mint_ice_servers`' STUN-only
//! fallback when `TURN_STATIC_AUTH_SECRET` is unset — except group voice has
//! no media-free fallback, so every method here simply reports the
//! misconfiguration instead of panicking.

use std::time::Duration;

use async_trait::async_trait;
use livekit_api::access_token::{AccessToken, VideoGrants};
use livekit_api::services::room::RoomClient;
use livekit_api::services::{ServerError, ServerErrorCode, ServiceError};

use crate::{
    ChannelName, ParticipantGrants, ParticipantIdentity, SfuAdapter, SfuRoomHandle, SfuToken,
    VoiceError,
};

pub struct LiveKitAdapter {
    api_key: String,
    api_secret: String,
    /// The `wss://...` URL handed to clients to connect directly to LiveKit
    /// (`docs/architecture/voice-architecture.md` §2.4) — distinct from the
    /// `http(s)://` host `RoomClient` uses for its server-side API calls.
    client_ws_url: String,
    room_client: RoomClient,
}

impl LiveKitAdapter {
    /// `client_ws_url` is handed out to desktop clients; `internal_url` is
    /// what the server itself dials for room-management API calls — they
    /// differ whenever clients and the server reach LiveKit through
    /// different hostnames (see `AppConfig::livekit_internal_url`).
    pub fn new(client_ws_url: &str, internal_url: &str, api_key: &str, api_secret: &str) -> Self {
        let service_host = to_http_url(internal_url);
        Self {
            api_key: api_key.to_string(),
            api_secret: api_secret.to_string(),
            client_ws_url: client_ws_url.to_string(),
            room_client: RoomClient::with_api_key(&service_host, api_key, api_secret),
        }
    }
}

#[async_trait]
impl SfuAdapter for LiveKitAdapter {
    async fn mint_channel_token(
        &self,
        channel: &ChannelName,
        participant: &ParticipantIdentity,
        grants: ParticipantGrants,
        ttl: Duration,
    ) -> Result<SfuToken, VoiceError> {
        let token = AccessToken::with_api_key(&self.api_key, &self.api_secret)
            .with_identity(&participant.0)
            .with_ttl(ttl)
            .with_grants(VideoGrants {
                room_join: true,
                room: channel.0.clone(),
                can_publish: Some(grants.can_publish),
                can_subscribe: Some(grants.can_subscribe),
                ..Default::default()
            })
            .to_jwt()
            .map_err(|err| VoiceError::Sfu(format!("{err:?}")))?;

        Ok(SfuToken {
            token,
            ws_url: self.client_ws_url.clone(),
        })
    }

    async fn ensure_room(&self, channel: &ChannelName) -> Result<SfuRoomHandle, VoiceError> {
        self.room_client
            .create_room(&channel.0, Default::default())
            .await
            .map_err(|err| VoiceError::Sfu(format!("{err:?}")))?;
        Ok(SfuRoomHandle {
            room_name: channel.0.clone(),
        })
    }

    async fn remove_participant(
        &self,
        channel: &ChannelName,
        participant: &ParticipantIdentity,
    ) -> Result<(), VoiceError> {
        match self
            .room_client
            .remove_participant(&channel.0, &participant.0)
            .await
        {
            // Kicking someone who disconnected (or never actually opened a
            // LiveKit session) a moment before the owner's kick request
            // lands is not a failure — the desired end state ("this user is
            // not in the SFU session") already holds.
            Err(ServiceError::Twirp(ServerError::Twirp(code)))
                if code.code == ServerErrorCode::NOT_FOUND => {}
            Err(err) => return Err(VoiceError::Sfu(format!("{err:?}"))),
            Ok(_) => {}
        }
        Ok(())
    }

    async fn close_room(&self, channel: &ChannelName) -> Result<(), VoiceError> {
        match self.room_client.delete_room(&channel.0).await {
            // LiveKit auto-closes a room once its last participant leaves,
            // so by the time an owner deletes a channel nobody's currently
            // in, the room is often already gone — that's the desired end
            // state, not a failure. Reproduced live: deleting a channel
            // right after its only member left/was kicked returned 500
            // before this matched `remove_participant`'s same tolerance.
            Err(ServiceError::Twirp(ServerError::Twirp(code)))
                if code.code == ServerErrorCode::NOT_FOUND => {}
            Err(err) => return Err(VoiceError::Sfu(format!("{err:?}"))),
            Ok(_) => {}
        }
        Ok(())
    }
}

/// LiveKit's own SDKs across languages accept one URL for both client
/// WebSocket connections and the server-side HTTP API, translating the
/// scheme internally; we do the translation ourselves before constructing
/// `RoomClient` rather than depend on that undocumented-for-Rust behavior.
fn to_http_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = url.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        url.to_string()
    }
}

/// Used when `LIVEKIT_URL`/`LIVEKIT_API_KEY`/`LIVEKIT_API_SECRET` aren't all
/// configured — every method reports the misconfiguration as an
/// `AppError::Internal` (via `VoiceError`) rather than the server failing to
/// start or panicking on first use.
pub struct UnconfiguredSfuAdapter;

#[async_trait]
impl SfuAdapter for UnconfiguredSfuAdapter {
    async fn mint_channel_token(
        &self,
        _channel: &ChannelName,
        _participant: &ParticipantIdentity,
        _grants: ParticipantGrants,
        _ttl: Duration,
    ) -> Result<SfuToken, VoiceError> {
        Err(unconfigured())
    }

    async fn ensure_room(&self, _channel: &ChannelName) -> Result<SfuRoomHandle, VoiceError> {
        Err(unconfigured())
    }

    async fn remove_participant(
        &self,
        _channel: &ChannelName,
        _participant: &ParticipantIdentity,
    ) -> Result<(), VoiceError> {
        Err(unconfigured())
    }

    async fn close_room(&self, _channel: &ChannelName) -> Result<(), VoiceError> {
        Err(unconfigured())
    }
}

fn unconfigured() -> VoiceError {
    VoiceError::Sfu(
        "LiveKit is not configured — set LIVEKIT_URL, LIVEKIT_API_KEY and LIVEKIT_API_SECRET"
            .to_string(),
    )
}
