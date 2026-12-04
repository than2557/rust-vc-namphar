use axum::Json;
use axum::extract::{Path, State};
use rusttalk_common::Id;
use rusttalk_core::AppState;
use rusttalk_protocol::rest::voice::{CallDto, CreateCallRequest, IceServersResponse};
use rusttalk_protocol::ws::{Envelope, EventType};
use serde_json::json;

use crate::error::ApiError;
use crate::extractors::AuthUser;

pub async fn place_call(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateCallRequest>,
) -> Result<Json<CallDto>, ApiError> {
    let call = rusttalk_voice::place_call(&state.pool, user.user_id, body.callee_id).await?;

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
    let call = rusttalk_voice::accept_call(&state.pool, call_id, user.user_id).await?;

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
    let call = rusttalk_voice::reject_call(&state.pool, call_id, user.user_id).await?;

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
        rusttalk_voice::end_call(&state.pool, call_id, user.user_id).await?;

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

    Ok(Json(call))
}

pub async fn get_ice_servers(
    State(state): State<AppState>,
    user: AuthUser,
) -> Json<IceServersResponse> {
    Json(rusttalk_voice::mint_ice_servers(
        &state.config,
        user.user_id,
    ))
}
