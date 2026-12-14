use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use namphar_vc_common::Id;
use namphar_vc_core::AppState;
use namphar_vc_protocol::rest::{
    DataResponse,
    voice::{
        CallDto, ChannelCreatedDto, ChannelTokenResponse, CreateCallRequest, CreateChannelRequest,
        CreateServerRequest, IceServersResponse, JoinChannelResponse, KickParticipantRequest,
        ServerDto, ServerWithChannelsDto,
    },
};
use namphar_vc_protocol::ws::{Envelope, EventType};
use namphar_vc_voice::{ChannelMembershipChange, SfuAdapter};
use serde_json::json;

use crate::error::ApiError;
use crate::extractors::{AppJson, AuthUser};

pub async fn place_call(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<CreateCallRequest>,
) -> Result<Json<CallDto>, ApiError> {
    state
        .rate_limiters
        .call_initiation_per_account
        .check(&user.user_id.to_string())
        .map_err(namphar_vc_core::AppError::RateLimited)?;

    let call = namphar_vc_voice::place_call(&state.pool, user.user_id, body.callee_id).await?;

    let envelope = Envelope::new(
        EventType::CallIncoming,
        Some(user.user_id),
        json!({ "call_id": call.id, "caller_id": call.caller_id }),
    )
    .with_room(call.id);
    state
        .connections
        .send_to_user(call.callee_id, envelope)
        .await;

    Ok(Json(call))
}

pub async fn accept_call(
    State(state): State<AppState>,
    user: AuthUser,
    Path(call_id): Path<Id>,
) -> Result<Json<CallDto>, ApiError> {
    let call = namphar_vc_voice::accept_call(&state.pool, call_id, user.user_id).await?;

    let envelope = Envelope::new(
        EventType::CallAccepted,
        Some(user.user_id),
        json!({ "call_id": call.id }),
    )
    .with_room(call.id);
    state
        .connections
        .send_to_user(call.caller_id, envelope)
        .await;

    Ok(Json(call))
}

pub async fn reject_call(
    State(state): State<AppState>,
    user: AuthUser,
    Path(call_id): Path<Id>,
) -> Result<Json<CallDto>, ApiError> {
    let call = namphar_vc_voice::reject_call(&state.pool, call_id, user.user_id).await?;

    let envelope = Envelope::new(
        EventType::CallRejected,
        Some(user.user_id),
        json!({ "call_id": call.id }),
    )
    .with_room(call.id);
    state
        .connections
        .send_to_user(call.caller_id, envelope)
        .await;

    Ok(Json(call))
}

pub async fn end_call(
    State(state): State<AppState>,
    user: AuthUser,
    Path(call_id): Path<Id>,
) -> Result<Json<CallDto>, ApiError> {
    let (call, other_participant) =
        namphar_vc_voice::end_call(&state.pool, call_id, user.user_id).await?;

    let envelope = Envelope::new(
        EventType::CallEnded,
        Some(user.user_id),
        json!({ "call_id": call.id, "reason": "hangup" }),
    )
    .with_room(call.id);
    state
        .connections
        .send_to_user(other_participant, envelope)
        .await;

    // A ringing call that ends (rather than being explicitly rejected) is a
    // missed call for the callee — unless the callee is the one who ended
    // it themselves, in which case they already know.
    if call.status == "missed" && user.user_id != call.callee_id {
        notify_missed_call(&state, &call).await?;
    }

    Ok(Json(call))
}

async fn notify_missed_call(state: &AppState, call: &CallDto) -> Result<(), ApiError> {
    let Some(notification) = namphar_vc_notifications::notify_missed_call(
        &state.pool,
        call.callee_id,
        call.caller_id,
        call.id,
    )
    .await?
    else {
        return Ok(());
    };

    let envelope = Envelope::new(
        EventType::NotificationCreated,
        Some(call.caller_id),
        json!({
            "id": notification.id,
            "kind": notification.kind,
            "payload": notification.payload,
            "created_at": namphar_vc_protocol::rfc3339(notification.created_at),
        }),
    );
    state
        .connections
        .send_to_user(call.callee_id, envelope)
        .await;
    Ok(())
}

pub async fn get_ice_servers(
    State(state): State<AppState>,
    user: AuthUser,
) -> Json<IceServersResponse> {
    Json(namphar_vc_voice::mint_ice_servers(
        &state.config,
        user.user_id,
    ))
}

// --- Phase 4: servers + persistent voice channels ---

pub async fn list_servers(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<DataResponse<ServerDto>>, ApiError> {
    let servers = namphar_vc_voice::list_servers(&state.pool, user.user_id).await?;
    Ok(Json(DataResponse { data: servers }))
}

pub async fn create_server(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<CreateServerRequest>,
) -> Result<(StatusCode, Json<ServerDto>), ApiError> {
    let server = namphar_vc_voice::create_server(&state.pool, user.user_id, &body.name).await?;
    Ok((StatusCode::CREATED, Json(server)))
}

pub async fn get_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(server_id): Path<Id>,
) -> Result<Json<ServerWithChannelsDto>, ApiError> {
    let server = namphar_vc_voice::get_server(&state.pool, server_id, user.user_id).await?;
    Ok(Json(server))
}

pub async fn join_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(server_id): Path<Id>,
) -> Result<StatusCode, ApiError> {
    namphar_vc_voice::join_server(&state.pool, server_id, user.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn create_channel(
    State(state): State<AppState>,
    State(sfu): State<Arc<dyn SfuAdapter>>,
    user: AuthUser,
    Path(server_id): Path<Id>,
    AppJson(body): AppJson<CreateChannelRequest>,
) -> Result<(StatusCode, Json<ChannelCreatedDto>), ApiError> {
    let channel = namphar_vc_voice::create_channel(
        &state.pool,
        sfu.as_ref(),
        server_id,
        user.user_id,
        &body.name,
    )
    .await?;

    let member_ids = namphar_vc_voice::server_member_ids(&state.pool, server_id).await?;
    let envelope = Envelope::new(
        EventType::VoiceChannelCreated,
        Some(user.user_id),
        json!({
            "name": channel.name,
            "server_id": channel.server_id,
            "max_participants": channel.max_participants,
        }),
    )
    .with_room(channel.id);
    state.connections.send_to_users(&member_ids, envelope).await;

    Ok((StatusCode::CREATED, Json(channel)))
}

pub async fn delete_channel(
    State(state): State<AppState>,
    State(sfu): State<Arc<dyn SfuAdapter>>,
    user: AuthUser,
    Path(channel_id): Path<Id>,
) -> Result<StatusCode, ApiError> {
    let server_id =
        namphar_vc_voice::delete_channel(&state.pool, sfu.as_ref(), channel_id, user.user_id)
            .await?;

    let member_ids = namphar_vc_voice::server_member_ids(&state.pool, server_id).await?;
    let envelope = Envelope::new(
        EventType::VoiceChannelDeleted,
        Some(user.user_id),
        json!({ "server_id": server_id }),
    )
    .with_room(channel_id);
    state.connections.send_to_users(&member_ids, envelope).await;

    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_server(
    State(state): State<AppState>,
    State(sfu): State<Arc<dyn SfuAdapter>>,
    user: AuthUser,
    Path(server_id): Path<Id>,
) -> Result<StatusCode, ApiError> {
    let member_ids =
        namphar_vc_voice::delete_server(&state.pool, sfu.as_ref(), server_id, user.user_id).await?;

    let envelope = Envelope::new(
        EventType::ServerDeleted,
        Some(user.user_id),
        json!({ "server_id": server_id }),
    );
    state.connections.send_to_users(&member_ids, envelope).await;

    Ok(StatusCode::NO_CONTENT)
}

pub async fn join_channel(
    State(state): State<AppState>,
    user: AuthUser,
    Path(channel_id): Path<Id>,
) -> Result<Json<JoinChannelResponse>, ApiError> {
    let (response, change) =
        namphar_vc_voice::join_channel(&state.pool, channel_id, user.user_id).await?;

    broadcast_membership_change(
        &state,
        channel_id,
        user.user_id,
        EventType::VoiceChannelMemberJoined,
        &change,
    )
    .await?;

    Ok(Json(response))
}

pub async fn leave_channel(
    State(state): State<AppState>,
    user: AuthUser,
    Path(channel_id): Path<Id>,
) -> Result<StatusCode, ApiError> {
    let change = namphar_vc_voice::leave_channel(&state.pool, channel_id, user.user_id).await?;

    broadcast_membership_change(
        &state,
        channel_id,
        user.user_id,
        EventType::VoiceChannelMemberLeft,
        &change,
    )
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

pub async fn mint_channel_token(
    State(state): State<AppState>,
    State(sfu): State<Arc<dyn SfuAdapter>>,
    user: AuthUser,
    Path(channel_id): Path<Id>,
) -> Result<Json<ChannelTokenResponse>, ApiError> {
    state
        .rate_limiters
        .channel_token_mint_per_account
        .check(&user.user_id.to_string())
        .map_err(namphar_vc_core::AppError::RateLimited)?;

    let (response, implicit_join) = namphar_vc_voice::mint_channel_token(
        &state.pool,
        sfu.as_ref(),
        &state.config,
        channel_id,
        user.user_id,
    )
    .await?;

    if let Some(change) = &implicit_join {
        broadcast_membership_change(
            &state,
            channel_id,
            user.user_id,
            EventType::VoiceChannelMemberJoined,
            change,
        )
        .await?;
    }

    Ok(Json(response))
}

/// Owner-only moderation action — not yet in `docs/api/rest-api.md`'s Voice
/// section when it was first written; added alongside the implementation
/// since the roadmap's Phase 4 acceptance criteria explicitly requires it
/// (kick a participant from a channel).
pub async fn kick_participant(
    State(state): State<AppState>,
    State(sfu): State<Arc<dyn SfuAdapter>>,
    user: AuthUser,
    Path(channel_id): Path<Id>,
    AppJson(body): AppJson<KickParticipantRequest>,
) -> Result<StatusCode, ApiError> {
    let change = namphar_vc_voice::kick_participant(
        &state.pool,
        sfu.as_ref(),
        channel_id,
        user.user_id,
        body.user_id,
    )
    .await?;

    broadcast_membership_change(
        &state,
        channel_id,
        body.user_id,
        EventType::VoiceChannelMemberLeft,
        &change,
    )
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

/// Broadcasts a `voice.channel.member_joined`/`member_left` event to every
/// member of the channel's owning server (not just its occupants) — the
/// defining TS3 "see before you join" property, per
/// `docs/architecture/voice-architecture.md` §2.5.
async fn broadcast_membership_change(
    state: &AppState,
    channel_id: Id,
    subject_user_id: Id,
    event_type: EventType,
    change: &ChannelMembershipChange,
) -> Result<(), ApiError> {
    let member_ids = namphar_vc_voice::server_member_ids(&state.pool, change.server_id).await?;
    let envelope = Envelope::new(
        event_type,
        Some(subject_user_id),
        json!({ "user_id": subject_user_id, "member_count": change.member_count }),
    )
    .with_room(channel_id);
    state.connections.send_to_users(&member_ids, envelope).await;
    Ok(())
}
