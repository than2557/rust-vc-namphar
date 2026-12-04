use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallDto {
    pub id: Id,
    pub caller_id: Id,
    pub callee_id: Id,
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub accepted_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCallRequest {
    pub callee_id: Id,
}

/// One entry of the `RTCPeerConnection({ iceServers: [...] })` config the
/// client builds its `RTCPeerConnection` with — mirrors the browser's own
/// `RTCIceServer` shape so the frontend can pass this straight through.
#[derive(Debug, Clone, Serialize)]
pub struct IceServerDto {
    pub urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IceServersResponse {
    pub ice_servers: Vec<IceServerDto>,
    pub ttl_seconds: i64,
}

// --- Phase 4: servers + persistent voice channels (`docs/api/rest-api.md` §Voice) ---

#[derive(Debug, Clone, Deserialize)]
pub struct CreateServerRequest {
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerDto {
    pub id: Id,
    pub name: String,
    pub owner_id: Option<Id>,
    pub icon_url: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// `GET /servers/{server_id}` — a server plus its full channel list,
/// including every channel's current members (this is how the channel-list
/// UI shows live presence for channels the caller hasn't joined, see
/// `docs/architecture/voice-architecture.md` §2.5).
#[derive(Debug, Clone, Serialize)]
pub struct ServerWithChannelsDto {
    pub id: Id,
    pub name: String,
    pub owner_id: Option<Id>,
    pub icon_url: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub channels: Vec<VoiceChannelDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceChannelMemberDto {
    pub user_id: Id,
    pub is_muted: bool,
    pub is_speaking: bool,
}

/// A channel as listed inside `GET /servers/{server_id}` — includes every
/// current member, even ones the caller hasn't joined alongside.
#[derive(Debug, Clone, Serialize)]
pub struct VoiceChannelDto {
    pub id: Id,
    pub name: String,
    pub max_participants: i32,
    pub member_count: i64,
    pub members: Vec<VoiceChannelMemberDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateChannelRequest {
    pub name: String,
}

/// `POST /servers/{server_id}/channels` response — deliberately lighter than
/// [`VoiceChannelDto`] (no `members`, since a just-created channel always
/// has zero).
#[derive(Debug, Clone, Serialize)]
pub struct ChannelCreatedDto {
    pub id: Id,
    pub name: String,
    pub server_id: Id,
    pub max_participants: i32,
    pub member_count: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize)]
pub struct JoinChannelResponse {
    pub channel_id: Id,
    pub user_id: Id,
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChannelTokenResponse {
    pub token: String,
    pub livekit_ws_url: String,
    pub expires_in: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KickParticipantRequest {
    pub user_id: Id,
}
