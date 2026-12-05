use std::sync::Arc;

use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use namphar_vc_common::Id;
use namphar_vc_core::{AppError, AppState};
use namphar_vc_messaging::AttachmentStorage;
use namphar_vc_protocol::rest::conversation::{
    AddConversationMemberRequest, ConversationDto, ConversationMembershipDto,
    CreateConversationRequest,
};
use namphar_vc_protocol::rest::message::{
    AddReactionRequest, AttachmentDto, CreateMessageRequest, EditMessageRequest, MessageDto,
    MessageHistoryQuery, MessageSearchQuery, ReactionCountDto,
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

pub async fn search_messages(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<MessageSearchQuery>,
) -> Result<Json<DataResponse<MessageDto>>, ApiError> {
    let data =
        namphar_vc_messaging::search_messages(&state.pool, user.user_id, &query.q, query.limit)
            .await?;
    Ok(Json(DataResponse { data }))
}

pub async fn send_message(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conversation_id): Path<Id>,
    Json(body): Json<CreateMessageRequest>,
) -> Result<(StatusCode, Json<MessageDto>), ApiError> {
    state
        .rate_limiters
        .message_send_per_account
        .check(&user.user_id.to_string())
        .map_err(namphar_vc_core::AppError::RateLimited)?;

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

    notify_message_recipients(&state, conversation_id, user.user_id, &message, &recipients).await?;

    Ok((StatusCode::CREATED, Json(message)))
}

/// Mentions and direct messages generate a `notification.created` event per
/// recipient, respecting each recipient's `notification_preferences`
/// (`docs/roadmap.md` Phase 5). At most one notification per recipient per
/// message: a mentioned recipient gets `"mention"`, not also
/// `"direct_message"`.
async fn notify_message_recipients(
    state: &AppState,
    conversation_id: Id,
    sender_id: Id,
    message: &MessageDto,
    recipients: &[Id],
) -> Result<(), ApiError> {
    if recipients.is_empty() {
        return Ok(());
    }

    let mentioned_usernames = message
        .body
        .as_deref()
        .map(namphar_vc_notifications::extract_mentions)
        .unwrap_or_default();

    let members = if mentioned_usernames.is_empty() {
        Vec::new()
    } else {
        namphar_vc_messaging::list_members(&state.pool, conversation_id, sender_id).await?
    };

    let conversation =
        namphar_vc_messaging::get_conversation(&state.pool, conversation_id, sender_id).await?;

    for &recipient_id in recipients {
        let mentioned = members.iter().any(|m| {
            m.user_id == recipient_id
                && mentioned_usernames.contains(&m.username.to_ascii_lowercase())
        });

        let notification = if mentioned {
            namphar_vc_notifications::notify_mention(
                &state.pool,
                recipient_id,
                sender_id,
                conversation_id,
                message.id,
            )
            .await?
        } else if conversation.kind == "direct" {
            namphar_vc_notifications::notify_direct_message(
                &state.pool,
                recipient_id,
                sender_id,
                conversation_id,
                message.id,
            )
            .await?
        } else {
            None
        };

        if let Some(notification) = notification {
            let envelope = Envelope::new(
                EventType::NotificationCreated,
                Some(sender_id),
                json!({
                    "id": notification.id,
                    "kind": notification.kind,
                    "payload": notification.payload,
                    "created_at": namphar_vc_protocol::rfc3339(notification.created_at),
                }),
            );
            state.connections.send_to_user(recipient_id, envelope).await;
        }
    }

    Ok(())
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

pub async fn add_reaction(
    State(state): State<AppState>,
    user: AuthUser,
    Path(message_id): Path<Id>,
    Json(body): Json<AddReactionRequest>,
) -> Result<(StatusCode, Json<ReactionCountDto>), ApiError> {
    let (outcome, recipients) =
        namphar_vc_messaging::add_reaction(&state.pool, message_id, user.user_id, &body.emoji)
            .await?;

    let envelope = Envelope::new(
        EventType::MessageReactionAdded,
        Some(user.user_id),
        json!({
            "message_id": outcome.message_id,
            "emoji": outcome.emoji,
            "count": outcome.count,
            "user_id": user.user_id,
        }),
    )
    .with_conversation(outcome.conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok((
        StatusCode::CREATED,
        Json(ReactionCountDto {
            message_id: outcome.message_id,
            emoji: outcome.emoji,
            count: outcome.count,
        }),
    ))
}

pub async fn remove_reaction(
    State(state): State<AppState>,
    user: AuthUser,
    Path((message_id, emoji)): Path<(Id, String)>,
) -> Result<Json<ReactionCountDto>, ApiError> {
    let (outcome, recipients) =
        namphar_vc_messaging::remove_reaction(&state.pool, message_id, user.user_id, &emoji)
            .await?;

    let envelope = Envelope::new(
        EventType::MessageReactionRemoved,
        Some(user.user_id),
        json!({
            "message_id": outcome.message_id,
            "emoji": outcome.emoji,
            "count": outcome.count,
            "user_id": user.user_id,
        }),
    )
    .with_conversation(outcome.conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok(Json(ReactionCountDto {
        message_id: outcome.message_id,
        emoji: outcome.emoji,
        count: outcome.count,
    }))
}

/// Multipart upload: a single `file` field. Per-route body size limit is
/// applied via `DefaultBodyLimit::max(MAX_ATTACHMENT_SIZE_BYTES)` in
/// `routes::build_router`, so an oversized body is rejected before this
/// handler even runs; the explicit size check in
/// `namphar_vc_messaging::add_attachment` is defense in depth.
pub async fn add_attachment(
    State(state): State<AppState>,
    State(storage): State<Arc<dyn AttachmentStorage>>,
    user: AuthUser,
    Path(message_id): Path<Id>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<AttachmentDto>), ApiError> {
    let mut file_name: Option<String> = None;
    let mut bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError(AppError::Validation("invalid multipart body".into())))?
    {
        if field.name() == Some("file") {
            file_name = field.file_name().map(str::to_string);
            bytes = Some(
                field
                    .bytes()
                    .await
                    .map_err(|_| ApiError(AppError::Validation("invalid multipart body".into())))?
                    .to_vec(),
            );
        }
    }

    let bytes =
        bytes.ok_or_else(|| ApiError(AppError::Validation("missing \"file\" field".into())))?;
    let file_name = file_name.unwrap_or_else(|| "file".to_string());

    let (outcome, recipients) = namphar_vc_messaging::add_attachment(
        &state.pool,
        storage.as_ref(),
        message_id,
        user.user_id,
        &file_name,
        &bytes,
    )
    .await?;

    let envelope = Envelope::new(
        EventType::MessageAttachmentAdded,
        Some(user.user_id),
        json!({
            "message_id": outcome.message_id,
            "attachment": outcome.attachment,
        }),
    )
    .with_conversation(outcome.conversation_id);
    state.connections.send_to_users(&recipients, envelope).await;

    Ok((StatusCode::CREATED, Json(outcome.attachment)))
}

pub async fn download_attachment(
    State(state): State<AppState>,
    State(storage): State<Arc<dyn AttachmentStorage>>,
    user: AuthUser,
    Path(attachment_id): Path<Id>,
) -> Result<impl IntoResponse, ApiError> {
    let download =
        namphar_vc_messaging::get_attachment_for_download(&state.pool, attachment_id, user.user_id)
            .await?;

    let bytes = storage
        .read(&download.storage_path)
        .await
        .map_err(|err| ApiError(AppError::Internal(Box::new(err))))?;

    // Inline only for the stricter allow-list, to prevent a browser from
    // executing a non-media upload as script when it's opened directly —
    // the "non-executable path/content-disposition posture" requirement in
    // `docs/security/security-model.md` §8.
    let disposition_kind = if namphar_vc_messaging::INLINE_SAFE_ATTACHMENT_MIME_TYPES
        .contains(&download.content_type.as_str())
    {
        "inline"
    } else {
        "attachment"
    };
    let safe_file_name = download.file_name.replace('"', "'");

    let headers = [
        (header::CONTENT_TYPE, download.content_type),
        (
            header::CONTENT_DISPOSITION,
            format!("{disposition_kind}; filename=\"{safe_file_name}\""),
        ),
    ];

    Ok((headers, bytes))
}
