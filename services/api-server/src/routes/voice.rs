use axum::Json;
use axum::extract::{Path, State};
use namphar_vc_common::Id;
use namphar_vc_core::AppState;
use namphar_vc_protocol::rest::voice::{CallDto, CreateCallRequest, IceServersResponse};
use namphar_vc_protocol::ws::{Envelope, EventType};
use serde_json::json;

use crate::error::ApiError;
use crate::extractors::AuthUser;

pub async fn place_call(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateCallRequest>,
) -> Result<Json<CallDto>, ApiError> {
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

    Ok(Json(call))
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
