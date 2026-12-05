use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use namphar_vc_common::Id;
use namphar_vc_core::{AppError, AppState};
use namphar_vc_protocol::rest::conversation::{
    AddConversationMemberRequest, ConversationDto, ConversationMembershipDto,
    CreateConversationRequest,
};
use namphar_vc_protocol::rest::message::{
    CreateMessageRequest, EditMessageRequest, MessageDto, MessageHistoryQuery,
};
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
    match body.kind.as_str() {
        "direct" => {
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
        "group" => {
            let name = body.name.as_deref().unwrap_or_default();
            let dto = namphar_vc_messaging::create_group_conversation(
                &state.pool,
                user.user_id,
                name,
                body.server_id,
                &body.member_ids,
            )
            .await?;
            Ok((StatusCode::CREATED, Json(dto)))
        }
        other => Err(AppError::Validation(format!(
            "unknown conversation kind \"{other}\"; expected \"direct\" or \"group\""
        ))
        .into()),
    }
}

pub async fn get_conversation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Id>,
) -> Result<Json<ConversationDto>, ApiError> {
    let dto =
        namphar_vc_messaging::get_conversation(&state.pool, conversation_id, user.user_id).await?;
    Ok(Json(dto))
}

pub async fn list_members(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Id>,
) -> Result<Json<DataResponse<ConversationMembershipDto>>, ApiError> {
    let data =
        namphar_vc_messaging::list_members(&state.pool, conversation_id, user.user_id).await?;
    Ok(Json(DataResponse { data }))
}

pub async fn add_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Id>,
    Json(body): Json<AddConversationMemberRequest>,
) -> Result<(StatusCode, Json<ConversationMembershipDto>), ApiError> {
    let (membership, recipients) =
        namphar_vc_messaging::add_member(&state.pool, conversation_id, user.user_id, body.user_id)
            .await?;

    let envelope = Envelope::new(
        EventType::ConversationMemberAdded,
        Some(user.user_id),
        json!({
            "user_id": membership.user_id,
            "username": membership.username,
            "role": membership.role,
            "joined_at": namphar_vc_protocol::rfc3339(membership.joined_at),
            "member_count": recipients.len(),
        }),
    )
    .with_conversation(conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok((StatusCode::CREATED, Json(membership)))
}

pub async fn remove_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path((conversation_id, target_user_id)): Path<(Id, Id)>,
) -> Result<StatusCode, ApiError> {
    let recipients = namphar_vc_messaging::remove_member(
        &state.pool,
        conversation_id,
        user.user_id,
        target_user_id,
    )
    .await?;

    let envelope = Envelope::new(
        EventType::ConversationMemberRemoved,
        Some(user.user_id),
        json!({
            "user_id": target_user_id,
            "member_count": recipients.len() - 1,
        }),
    )
    .with_conversation(conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok(StatusCode::NO_CONTENT)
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

pub async fn edit_message(
    State(state): State<AppState>,
    user: AuthUser,
    Path(message_id): Path<Id>,
    Json(body): Json<EditMessageRequest>,
) -> Result<Json<MessageDto>, ApiError> {
    let (message, recipients) =
        namphar_vc_messaging::edit_message(&state.pool, message_id, user.user_id, &body.body)
            .await?;

    let envelope = Envelope::new(
        EventType::MessageUpdated,
        Some(user.user_id),
        json!({ "id": message.id, "body": message.body, "is_edited": message.is_edited }),
    )
    .with_conversation(message.conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok(Json(message))
}

pub async fn delete_message(
    State(state): State<AppState>,
    user: AuthUser,
    Path(message_id): Path<Id>,
) -> Result<StatusCode, ApiError> {
    let (message, recipients) =
        namphar_vc_messaging::delete_message(&state.pool, message_id, user.user_id).await?;

    let envelope = Envelope::new(
        EventType::MessageDeleted,
        Some(user.user_id),
        json!({ "id": message.id }),
    )
    .with_conversation(message.conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok(StatusCode::NO_CONTENT)
}
