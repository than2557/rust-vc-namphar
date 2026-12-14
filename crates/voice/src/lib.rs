//! Voice business logic.
//!
//! **Phase 3:** 1:1 call lifecycle (`place_call`/`accept_call`/`reject_call`/
//! `end_call`), WebRTC signaling relay authorization (`relay_target`), and
//! time-limited TURN credential minting (`mint_ice_servers`) — see
//! `docs/architecture/voice-architecture.md` §1.
//!
//! **Phase 4:** persistent, server-owned, TS3-style voice channels
//! (`create_server`/`join_server`/`get_server`,
//! `create_channel`/`delete_channel`/`join_channel`/`leave_channel`/
//! `mint_channel_token`/`kick_participant`) backed by a LiveKit SFU behind
//! the swappable [`SfuAdapter`] trait — see
//! `docs/architecture/voice-architecture.md` §2.
//!
//! Mirrors the shape of `crates/messaging`: pure business logic, no HTTP/WS
//! knowledge; `services/api-server` maps these onto `/api/v1/voice/*` and
//! `/api/v1/servers/*` and fans out the resulting WS events via
//! `crates/signaling`.

mod adapters;

pub use adapters::{LiveKitAdapter, UnconfiguredSfuAdapter};

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use namphar_vc_common::Id;
use namphar_vc_config::AppConfig;
use namphar_vc_core::AppError;
use namphar_vc_database::repositories::{
    CallRepository, ServerRepository, UserRepository, VoiceChannelRepository,
};
use namphar_vc_protocol::rest::voice::{
    CallDto, ChannelCreatedDto, ChannelTokenResponse, IceServerDto, IceServersResponse,
    JoinChannelResponse, ServerDto, ServerWithChannelsDto, VoiceChannelDto, VoiceChannelMemberDto,
};
use sha1::Sha1;
use sqlx::PgPool;
use time::OffsetDateTime;

/// Places a 1:1 call from `caller_id` to `callee_id`. Rejects a self-call,
/// an unknown callee, or either party already being on an active call
/// (`docs/api/rest-api.md` §Voice: `422 already_in_call`).
pub async fn place_call(pool: &PgPool, caller_id: Id, callee_id: Id) -> Result<CallDto, AppError> {
    if caller_id == callee_id {
        return Err(AppError::Validation("cannot call yourself".into()));
    }

    UserRepository::new(pool)
        .find_by_id(callee_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let calls = CallRepository::new(pool);
    if calls.has_active_call(caller_id).await? || calls.has_active_call(callee_id).await? {
        return Err(AppError::UnprocessableEntity(
            "already_in_call",
            "one of the parties is already on an active call".into(),
        ));
    }

    let call = calls
        .create(namphar_vc_common::new_id(), caller_id, callee_id)
        .await?;
    Ok(to_call_dto(call))
}

/// Accepts a `ringing` call. Only the callee may accept.
pub async fn accept_call(pool: &PgPool, call_id: Id, user_id: Id) -> Result<CallDto, AppError> {
    let calls = CallRepository::new(pool);
    let call = calls.find_by_id(call_id).await?.ok_or(AppError::NotFound)?;
    if call.callee_id != user_id {
        return Err(AppError::Forbidden);
    }

    let accepted = calls
        .accept(call_id)
        .await?
        .ok_or_else(|| AppError::Conflict("call is no longer ringing".into()))?;
    Ok(to_call_dto(accepted))
}

/// Rejects a `ringing` call. Only the callee may reject.
pub async fn reject_call(pool: &PgPool, call_id: Id, user_id: Id) -> Result<CallDto, AppError> {
    let calls = CallRepository::new(pool);
    let call = calls.find_by_id(call_id).await?.ok_or(AppError::NotFound)?;
    if call.callee_id != user_id {
        return Err(AppError::Forbidden);
    }

    let rejected = calls
        .reject(call_id)
        .await?
        .ok_or_else(|| AppError::Conflict("call is no longer ringing".into()))?;
    Ok(to_call_dto(rejected))
}

/// Ends a `ringing` (→ `missed`) or `accepted` (→ `ended`) call. Either
/// party may end it. Returns the call plus the *other* participant's id, so
/// the REST layer knows who to notify over WebSocket.
pub async fn end_call(pool: &PgPool, call_id: Id, user_id: Id) -> Result<(CallDto, Id), AppError> {
    let calls = CallRepository::new(pool);
    let call = calls.find_by_id(call_id).await?.ok_or(AppError::NotFound)?;
    if call.caller_id != user_id && call.callee_id != user_id {
        return Err(AppError::Forbidden);
    }

    let new_status = if call.status == "ringing" {
        "missed"
    } else {
        "ended"
    };
    let ended = calls
        .end(call_id, new_status)
        .await?
        .ok_or_else(|| AppError::Conflict("call has already ended".into()))?;

    let other = if user_id == ended.caller_id {
        ended.callee_id
    } else {
        ended.caller_id
    };
    Ok((to_call_dto(ended), other))
}

/// Authorizes an inbound `webrtc.offer`/`webrtc.answer`/`webrtc.ice_candidate`
/// frame and resolves its relay target: `sender_id` must be a party to
/// `call_id`, and the call must currently be `accepted` (signaling happens
/// only after both sides have confirmed the call, per the sequence in
/// `docs/architecture/voice-architecture.md` §1.3) — returns the *other*
/// participant's id to relay to, or `None` if unauthorized/not relayable.
pub async fn relay_target(pool: &PgPool, call_id: Id, sender_id: Id) -> Option<Id> {
    let call = CallRepository::new(pool).find_by_id(call_id).await.ok()??;
    if call.status != "accepted" {
        return None;
    }
    if call.caller_id == sender_id {
        Some(call.callee_id)
    } else if call.callee_id == sender_id {
        Some(call.caller_id)
    } else {
        None
    }
}

/// Mints time-limited TURN credentials using Coturn's `use-auth-secret` REST
/// API scheme (`username = "{expiry_unix_ts}:{user_id}"`,
/// `credential = base64(HMAC-SHA1(secret, username))`), alongside a plain
/// STUN entry. Returns STUN-only when no `TURN_STATIC_AUTH_SECRET` is
/// configured (dev fallback — direct/flat-network calls still work without
/// Coturn).
pub fn mint_ice_servers(config: &AppConfig, user_id: Id) -> IceServersResponse {
    let ttl = config.turn_credential_ttl_seconds;
    let host = &config.turn_public_host;
    let mut ice_servers = vec![IceServerDto {
        urls: vec![format!("stun:{host}:{}", config.turn_listen_port)],
        username: None,
        credential: None,
    }];

    if let Some(secret) = &config.turn_static_auth_secret {
        let expiry = OffsetDateTime::now_utc().unix_timestamp() + ttl;
        let username = format!("{expiry}:{user_id}");
        let credential = sign_turn_username(secret, &username);

        let mut urls = vec![
            format!("turn:{host}:{}?transport=udp", config.turn_listen_port),
            format!("turn:{host}:{}?transport=tcp", config.turn_listen_port),
        ];
        if let Some(tls_port) = config.turn_tls_port {
            urls.push(format!("turns:{host}:{tls_port}?transport=tcp"));
        }

        ice_servers.push(IceServerDto {
            urls,
            username: Some(username),
            credential: Some(credential),
        });
    }

    IceServersResponse {
        ice_servers,
        ttl_seconds: ttl,
    }
}

fn sign_turn_username(secret: &str, username: &str) -> String {
    use base64::Engine;
    let mut mac =
        Hmac::<Sha1>::new_from_slice(secret.as_bytes()).expect("HMAC accepts a key of any length");
    mac.update(username.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

fn to_server_dto(server: namphar_vc_database::models::Server) -> ServerDto {
    ServerDto {
        id: server.id,
        name: server.name,
        owner_id: server.owner_id,
        icon_url: server.icon_url,
        created_at: server.created_at,
    }
}

fn to_member_dto(member: namphar_vc_database::models::VoiceChannelMember) -> VoiceChannelMemberDto {
    VoiceChannelMemberDto {
        user_id: member.user_id,
        is_muted: member.is_muted,
        is_speaking: member.is_speaking,
    }
}

fn to_call_dto(call: namphar_vc_database::models::Call) -> CallDto {
    CallDto {
        id: call.id,
        caller_id: call.caller_id,
        callee_id: call.callee_id,
        status: call.status,
        accepted_at: call.started_at,
        ended_at: call.ended_at,
        created_at: call.created_at,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("SFU request failed: {0}")]
    Sfu(String),
}

impl From<VoiceError> for AppError {
    fn from(err: VoiceError) -> Self {
        AppError::Internal(Box::new(err))
    }
}

/// The SFU-facing room name for a voice channel (`voice_channels.sfu_room_name`).
#[derive(Debug, Clone)]
pub struct ChannelName(pub String);

/// The SFU-facing participant identity — Namphar VC uses the user's id as a string.
#[derive(Debug, Clone)]
pub struct ParticipantIdentity(pub String);

#[derive(Debug, Clone, Default)]
pub struct ParticipantGrants {
    pub can_publish: bool,
    pub can_subscribe: bool,
}

/// A minted, short-lived SFU access token plus the URL the client connects
/// to in order to use it.
#[derive(Debug, Clone)]
pub struct SfuToken {
    pub token: String,
    pub ws_url: String,
}

#[derive(Debug, Clone)]
pub struct SfuRoomHandle {
    pub room_name: String,
}

/// Adapter boundary for the SFU backing persistent voice channels, so
/// LiveKit (ADR-0007) can be swapped for another SFU later without touching
/// channel-control logic, REST handlers, or the WS event surface — see
/// `docs/architecture/voice-architecture.md` §2.6. Implemented today by
/// [`LiveKitAdapter`].
#[async_trait]
pub trait SfuAdapter: Send + Sync {
    /// Mint a short-lived access token scoped to one channel + participant.
    async fn mint_channel_token(
        &self,
        channel: &ChannelName,
        participant: &ParticipantIdentity,
        grants: ParticipantGrants,
        ttl: Duration,
    ) -> Result<SfuToken, VoiceError>;

    /// Ensure a channel's SFU room exists (idempotent). Called when the
    /// channel is created (pre-provisioned so it's instantly joinable), and
    /// is safe to call again later since it is idempotent.
    async fn ensure_room(&self, channel: &ChannelName) -> Result<SfuRoomHandle, VoiceError>;

    /// Forcibly remove a participant (used for moderation/kick).
    async fn remove_participant(
        &self,
        channel: &ChannelName,
        participant: &ParticipantIdentity,
    ) -> Result<(), VoiceError>;

    /// Tear down a channel's SFU room (used only when the channel itself is
    /// deleted by its owner — NOT when the last member merely leaves, since
    /// persistent channels stay listed at 0 members).
    async fn close_room(&self, channel: &ChannelName) -> Result<(), VoiceError>;
}

/// Everything a REST/WS handler needs after a channel's membership changes,
/// to broadcast `voice.channel.member_joined`/`member_left` to the owning
/// server's full member list (`docs/architecture/voice-architecture.md`
/// §2.5) — mirrors `messaging::ReceiptOutcome`'s role.
#[derive(Debug, Clone)]
pub struct ChannelMembershipChange {
    pub server_id: Id,
    pub member_count: i64,
}

/// Creates a server, with `owner_id` as both its owner and first member
/// (`docs/database/erd.md` §5; the full roles/permissions engine is Phase 6).
pub async fn create_server(pool: &PgPool, owner_id: Id, name: &str) -> Result<ServerDto, AppError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Validation("server name must not be empty".into()));
    }

    let server = ServerRepository::new(pool)
        .create(namphar_vc_common::new_id(), name, owner_id)
        .await?;
    Ok(to_server_dto(server))
}

/// Every server the caller belongs to — backs `GET /servers`, since Phase 4
/// has no discovery/invite system for servers the caller hasn't already
/// joined.
pub async fn list_servers(pool: &PgPool, user_id: Id) -> Result<Vec<ServerDto>, AppError> {
    let servers = ServerRepository::new(pool).list_for_user(user_id).await?;
    Ok(servers.into_iter().map(to_server_dto).collect())
}

/// Joins an existing server. Phase 4 deliberately has no invite/discovery
/// system — any authenticated user who knows a `server_id` may join it; a
/// real invite flow is out of scope for this phase (see
/// `docs/api/rest-api.md` §Voice's note on `POST /servers/{server_id}/join`).
pub async fn join_server(pool: &PgPool, server_id: Id, user_id: Id) -> Result<(), AppError> {
    let servers = ServerRepository::new(pool);
    servers
        .find_by_id(server_id)
        .await?
        .ok_or(AppError::NotFound)?;
    servers.add_member(server_id, user_id).await?;
    Ok(())
}

/// `GET /servers/{server_id}`: the server plus its full channel list, each
/// channel including every current member — including channels the caller
/// hasn't joined, which is what lets the channel-list UI show live presence
/// before joining (`docs/architecture/voice-architecture.md` §2.5).
pub async fn get_server(
    pool: &PgPool,
    server_id: Id,
    requester_id: Id,
) -> Result<ServerWithChannelsDto, AppError> {
    let servers = ServerRepository::new(pool);
    let server = servers
        .find_by_id(server_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if !servers.is_member(server_id, requester_id).await? {
        return Err(AppError::Forbidden);
    }

    let channels_repo = VoiceChannelRepository::new(pool);
    let channels = channels_repo.list_for_server(server_id).await?;
    let all_members = channels_repo.members_for_server(server_id).await?;

    let mut members_by_channel: HashMap<Id, Vec<namphar_vc_database::models::VoiceChannelMember>> =
        HashMap::new();
    for member in all_members {
        members_by_channel
            .entry(member.channel_id)
            .or_default()
            .push(member);
    }

    let channel_dtos = channels
        .into_iter()
        .map(|channel| {
            let members = members_by_channel.remove(&channel.id).unwrap_or_default();
            VoiceChannelDto {
                id: channel.id,
                name: channel.name,
                max_participants: channel.max_participants,
                member_count: members.len() as i64,
                members: members.into_iter().map(to_member_dto).collect(),
            }
        })
        .collect();

    Ok(ServerWithChannelsDto {
        id: server.id,
        name: server.name,
        owner_id: server.owner_id,
        icon_url: server.icon_url,
        created_at: server.created_at,
        channels: channel_dtos,
    })
}

/// Creates a persistent voice channel in a server's channel list. Owner-only
/// for Phase 4 (`docs/api/rest-api.md` §Voice). Pre-provisions the channel's
/// SFU room at creation time (not per-join) so it's instantly joinable, per
/// `docs/architecture/voice-architecture.md` §2.6.
pub async fn create_channel(
    pool: &PgPool,
    sfu: &dyn SfuAdapter,
    server_id: Id,
    requester_id: Id,
    name: &str,
) -> Result<ChannelCreatedDto, AppError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Validation(
            "channel name must not be empty".into(),
        ));
    }

    let server = ServerRepository::new(pool)
        .find_by_id(server_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if server.owner_id != Some(requester_id) {
        return Err(AppError::Forbidden);
    }

    let channel_id = namphar_vc_common::new_id();
    let sfu_room_name = format!("channel-{channel_id}");
    sfu.ensure_room(&ChannelName(sfu_room_name.clone())).await?;

    let channel = VoiceChannelRepository::new(pool)
        .create(channel_id, server_id, name, &sfu_room_name, requester_id)
        .await?;

    Ok(ChannelCreatedDto {
        id: channel.id,
        name: channel.name,
        server_id: channel.server_id,
        max_participants: channel.max_participants,
        member_count: 0,
        created_at: channel.created_at,
    })
}

/// Owner-only. Force-closes the channel's SFU room and marks it deleted
/// (`closed_at`) — unlike emptying out, this is the only thing that removes
/// a persistent channel from every member's channel list. Returns the
/// owning `server_id` so the caller can broadcast `voice.channel.deleted`.
pub async fn delete_channel(
    pool: &PgPool,
    sfu: &dyn SfuAdapter,
    channel_id: Id,
    requester_id: Id,
) -> Result<Id, AppError> {
    let channels = VoiceChannelRepository::new(pool);
    let channel = channels
        .find_by_id(channel_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if channel.closed_at.is_some() {
        return Err(AppError::NotFound);
    }

    let server = ServerRepository::new(pool)
        .find_by_id(channel.server_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if server.owner_id != Some(requester_id) {
        return Err(AppError::Forbidden);
    }

    sfu.close_room(&ChannelName(channel.sfu_room_name.clone()))
        .await?;
    channels
        .close(channel_id)
        .await?
        .ok_or_else(|| AppError::Conflict("channel is already deleted".into()))?;

    Ok(channel.server_id)
}

/// Owner-only. Closes every channel's SFU room, then hard-deletes the
/// server — `ON DELETE CASCADE` takes its membership, channels, channel
/// members and conversations with it. Returns the member list (fetched
/// before the delete) so the caller can broadcast `server.deleted`.
pub async fn delete_server(
    pool: &PgPool,
    sfu: &dyn SfuAdapter,
    server_id: Id,
    requester_id: Id,
) -> Result<Vec<Id>, AppError> {
    let servers = ServerRepository::new(pool);
    let server = servers
        .find_by_id(server_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if server.owner_id != Some(requester_id) {
        return Err(AppError::Forbidden);
    }

    let member_ids = servers.member_ids(server_id).await?;

    let channels = VoiceChannelRepository::new(pool)
        .list_for_server(server_id)
        .await?;
    for channel in channels {
        sfu.close_room(&ChannelName(channel.sfu_room_name)).await?;
    }

    servers.delete(server_id).await?;
    Ok(member_ids)
}

/// Registers channel membership server-side — a prerequisite to (and
/// distinct from) `mint_channel_token`, which actually hands out SFU
/// credentials. Enforces the 20-participant cap
/// (`docs/architecture/voice-architecture.md` §2.3).
pub async fn join_channel(
    pool: &PgPool,
    channel_id: Id,
    user_id: Id,
) -> Result<(JoinChannelResponse, ChannelMembershipChange), AppError> {
    let channels = VoiceChannelRepository::new(pool);
    let channel = channels
        .find_by_id(channel_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if channel.closed_at.is_some() {
        return Err(AppError::NotFound);
    }

    if !ServerRepository::new(pool)
        .is_member(channel.server_id, user_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    if !channels.is_member(channel_id, user_id).await? {
        let count = channels.member_count(channel_id).await?;
        if count >= i64::from(channel.max_participants) {
            return Err(AppError::UnprocessableEntity(
                "channel_full",
                "this voice channel is at its participant cap".into(),
            ));
        }
    }

    let member = channels.add_member(channel_id, user_id).await?;
    let member_count = channels.member_count(channel_id).await?;

    Ok((
        JoinChannelResponse {
            channel_id,
            user_id,
            joined_at: member.joined_at,
        },
        ChannelMembershipChange {
            server_id: channel.server_id,
            member_count,
        },
    ))
}

/// The `voice_channels` row itself is unaffected — it remains listed, even
/// at zero members (`docs/database/erd.md` §3).
pub async fn leave_channel(
    pool: &PgPool,
    channel_id: Id,
    user_id: Id,
) -> Result<ChannelMembershipChange, AppError> {
    let channels = VoiceChannelRepository::new(pool);
    let channel = channels
        .find_by_id(channel_id)
        .await?
        .ok_or(AppError::NotFound)?;

    channels.remove_member(channel_id, user_id).await?;
    let member_count = channels.member_count(channel_id).await?;

    Ok(ChannelMembershipChange {
        server_id: channel.server_id,
        member_count,
    })
}

/// Mints a short-lived LiveKit access token for the caller to join this
/// channel's SFU session (`docs/architecture/voice-architecture.md` §2.4).
/// Performs the `join` implicitly if the caller isn't already a member and
/// the channel isn't full (`docs/api/rest-api.md` §Voice) — the second
/// return value is `Some` only when that implicit join happened, so the
/// caller knows whether to also broadcast `voice.channel.member_joined`.
pub async fn mint_channel_token(
    pool: &PgPool,
    sfu: &dyn SfuAdapter,
    config: &AppConfig,
    channel_id: Id,
    user_id: Id,
) -> Result<(ChannelTokenResponse, Option<ChannelMembershipChange>), AppError> {
    let channels = VoiceChannelRepository::new(pool);
    let channel = channels
        .find_by_id(channel_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if channel.closed_at.is_some() {
        return Err(AppError::NotFound);
    }

    if !ServerRepository::new(pool)
        .is_member(channel.server_id, user_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    let already_member = channels.is_member(channel_id, user_id).await?;
    let mut membership_change = None;
    if !already_member {
        let count = channels.member_count(channel_id).await?;
        if count >= i64::from(channel.max_participants) {
            return Err(AppError::UnprocessableEntity(
                "channel_full",
                "this voice channel is at its participant cap".into(),
            ));
        }
        channels.add_member(channel_id, user_id).await?;
        membership_change = Some(ChannelMembershipChange {
            server_id: channel.server_id,
            member_count: channels.member_count(channel_id).await?,
        });
    }

    let ttl_seconds = config.livekit_token_ttl_seconds.max(1);
    let token = sfu
        .mint_channel_token(
            &ChannelName(channel.sfu_room_name.clone()),
            &ParticipantIdentity(user_id.to_string()),
            ParticipantGrants {
                can_publish: true,
                can_subscribe: true,
            },
            Duration::from_secs(ttl_seconds as u64),
        )
        .await?;

    Ok((
        ChannelTokenResponse {
            token: token.token,
            livekit_ws_url: token.ws_url,
            expires_in: ttl_seconds,
        },
        membership_change,
    ))
}

/// Owner-only moderation: forcibly removes a participant from a channel's
/// live SFU session and clears their membership row — the channel itself
/// stays listed and joinable (`docs/architecture/voice-architecture.md`
/// §2.7).
pub async fn kick_participant(
    pool: &PgPool,
    sfu: &dyn SfuAdapter,
    channel_id: Id,
    requester_id: Id,
    target_user_id: Id,
) -> Result<ChannelMembershipChange, AppError> {
    let channels = VoiceChannelRepository::new(pool);
    let channel = channels
        .find_by_id(channel_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if channel.closed_at.is_some() {
        return Err(AppError::NotFound);
    }

    let server = ServerRepository::new(pool)
        .find_by_id(channel.server_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if server.owner_id != Some(requester_id) {
        return Err(AppError::Forbidden);
    }

    sfu.remove_participant(
        &ChannelName(channel.sfu_room_name.clone()),
        &ParticipantIdentity(target_user_id.to_string()),
    )
    .await?;
    channels.remove_member(channel_id, target_user_id).await?;
    let member_count = channels.member_count(channel_id).await?;

    Ok(ChannelMembershipChange {
        server_id: channel.server_id,
        member_count,
    })
}

/// Every member of `server_id` — used by the REST layer to resolve the WS
/// broadcast audience for `voice.channel.*` events (every member of the
/// owning server, not just the channel's occupants, per
/// `docs/architecture/voice-architecture.md` §2.5).
pub async fn server_member_ids(pool: &PgPool, server_id: Id) -> Result<Vec<Id>, AppError> {
    Ok(ServerRepository::new(pool).member_ids(server_id).await?)
}

/// Client-reported mute/speaking-state update (`docs/api/websocket-events.md`
/// §4.6's `voice.channel.member_updated` — WS-native, like `message.typing`
/// and the `webrtc.*` relay, since this is ephemeral, frequently-changing
/// state with no REST equivalent). `None` fields are left unchanged. Returns
/// `None` if the caller isn't currently a member of the channel (stale
/// client state — the WS handler just drops it).
pub async fn update_member_state(
    pool: &PgPool,
    channel_id: Id,
    user_id: Id,
    is_muted: Option<bool>,
    is_speaking: Option<bool>,
) -> Result<Option<(VoiceChannelMemberDto, Id)>, AppError> {
    let channels = VoiceChannelRepository::new(pool);
    let channel = channels
        .find_by_id(channel_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let updated = channels
        .update_member_state(channel_id, user_id, is_muted, is_speaking)
        .await?;
    Ok(updated.map(|member| (to_member_dto(member), channel.server_id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_signature_is_deterministic_for_the_same_username() {
        let a = sign_turn_username("secret", "1234:user");
        let b = sign_turn_username("secret", "1234:user");
        assert_eq!(a, b);
    }

    #[test]
    fn turn_signature_differs_for_different_usernames() {
        let a = sign_turn_username("secret", "1234:user-a");
        let b = sign_turn_username("secret", "1234:user-b");
        assert_ne!(a, b);
    }

    #[test]
    fn mint_ice_servers_is_stun_only_without_a_configured_secret() {
        let config = test_config(None);
        let user_id = namphar_vc_common::new_id();
        let response = mint_ice_servers(&config, user_id);
        assert_eq!(response.ice_servers.len(), 1);
        assert!(response.ice_servers[0].urls[0].starts_with("stun:"));
    }

    #[test]
    fn mint_ice_servers_includes_turn_and_turns_when_secret_is_configured() {
        let config = test_config(Some("shh".to_string()));
        let user_id = namphar_vc_common::new_id();
        let response = mint_ice_servers(&config, user_id);
        assert_eq!(response.ice_servers.len(), 2);
        let turn = &response.ice_servers[1];
        assert!(
            turn.username
                .as_deref()
                .unwrap()
                .ends_with(&user_id.to_string())
        );
        assert!(turn.urls.iter().any(|u| u.starts_with("turn:")));
        assert!(turn.urls.iter().any(|u| u.starts_with("turns:")));
    }

    fn test_config(turn_static_auth_secret: Option<String>) -> AppConfig {
        AppConfig {
            bind_address: "0.0.0.0:8080".into(),
            database_url: "postgres://localhost/test".into(),
            redis_url: None,
            jwt_secret: "test".into(),
            access_token_ttl_seconds: 900,
            refresh_token_ttl_seconds: 2_592_000,
            livekit_url: None,
            livekit_internal_url: None,
            livekit_api_key: None,
            livekit_api_secret: None,
            livekit_token_ttl_seconds: 60,
            cors_allowed_origins: vec![],
            turn_realm: "namphar-vc.local".into(),
            turn_static_auth_secret,
            turn_public_host: "localhost".into(),
            turn_listen_port: 3478,
            turn_tls_port: Some(5349),
            turn_credential_ttl_seconds: 3600,
            attachments_dir: "./data/attachments".into(),
            avatars_dir: "./data/avatars".into(),
        }
    }
}
