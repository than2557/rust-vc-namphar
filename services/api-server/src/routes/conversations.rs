use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use namphar_vc_common::Id;
use namphar_vc_core::{AppError, AppState};
use namphar_vc_protocol::rest::conversation::{ConversationDto, CreateConversationRequest};
use namphar_vc_protocol::rest::message::{CreateMessageRequest, MessageDto, MessageHistoryQuery};
use namphar_vc_protocol::rest::{DataResponse, PagedResponse};
use namphar_vc_protocol::ws::{Envelope, EventType};
use serde_json::json;

use crate::error::ApiError;
use crate::extractors::AuthUser;

pub async fn list_conversations(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<DataResponse<ConversationDto>>, ApiError> {
    let data = namphar_vc_messaging::list_conversations(&state.pool, user.user_id).await?;
    Ok(Json(DataResponse { data }))
}

pub async fn create_conversation(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateConversationRequest>,
) -> Result<(StatusCode, Json<ConversationDto>), ApiError> {
    if body.kind != "direct" {
        return Err(AppError::Validation(
            "only kind=\"direct\" conversations are supported in this version; group \
             conversations are Phase 5 work"
                .into(),
        )
        .into());
    }
    if body.member_ids.len() != 1 {
        return Err(AppError::Validation(
            "a direct conversation requires exactly one other member_id".into(),
        )
        .into());
    }

    let (dto, is_new) = namphar_vc_messaging::create_direct_conversation(
        &state.pool,
        user.user_id,
        body.member_ids[0],
    )
    .await?;
    let status = if is_new {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(dto)))
}

pub async fn list_messages(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Id>,
    Query(query): Query<MessageHistoryQuery>,
) -> Result<Json<PagedResponse<MessageDto>>, ApiError> {
    let page = namphar_vc_messaging::list_messages(
        &state.pool,
        conversation_id,
        user.user_id,
        query.limit,
        query.before.as_deref(),
    )
    .await?;
    Ok(Json(PagedResponse {
        data: page.items,
        next_cursor: page.next_cursor,
    }))
}

pub async fn send_message(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Id>,
    Json(body): Json<CreateMessageRequest>,
) -> Result<(StatusCode, Json<MessageDto>), ApiError> {
    let (message, recipients) =
        namphar_vc_messaging::send_message(&state.pool, conversation_id, user.user_id, &body.body)
            .await?;

    let envelope = Envelope::new(
        EventType::MessageCreated,
        Some(user.user_id),
        json!({
            "id": message.id,
            "author_id": message.sender_id,
            "body": message.body,
            "is_edited": message.is_edited,
            "attachments": [],
            "created_at": namphar_vc_protocol::rfc3339(message.created_at),
        }),
    )
    .with_conversation(conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok((StatusCode::CREATED, Json(message)))
}
