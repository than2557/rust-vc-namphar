//! Conversation and message business logic (Phase 2 — Real-time Messaging).
//!
//! Mirrors the shape of `crates/auth`: this crate owns the *rules*
//! (membership checks, keyset pagination, receipt bookkeeping); it knows
//! nothing about HTTP or WebSocket transport. `services/api-server` maps
//! these calls onto the `/api/v1/conversations`/`/messages` REST routes
//! (`docs/api/rest-api.md`) and uses the `Vec<Id>` recipient lists returned
//! here to fan events out via `crates/signaling`.
//!
//! Only direct (1:1) conversations are implemented. Group conversations,
//! attachments, reactions, edit/delete, and search are Phase 5 work
//! (`docs/roadmap.md`).

use namphar_vc_common::Id;
use namphar_vc_common::pagination::{Cursor, Page, clamp_page_size};
use namphar_vc_core::AppError;
use namphar_vc_database::repositories::{
    ConversationRepository, MessageRepository, UserRepository,
};
use namphar_vc_protocol::rest::conversation::{ConversationDto, ConversationMemberDto};
use namphar_vc_protocol::rest::message::MessageDto;
use sqlx::PgPool;
use time::OffsetDateTime;

/// Creates (or, per the dedup rule in `docs/database/erd.md` §2, returns the
/// existing) direct conversation between `requester_id` and `other_user_id`.
/// The returned `bool` is `true` when a new conversation was created, `false`
/// when an existing one was returned — the REST layer uses it to pick
/// `201 Created` vs `200 OK` (`docs/api/rest-api.md` §Conversations).
pub async fn create_direct_conversation(
    pool: &PgPool,
    requester_id: Id,
    other_user_id: Id,
) -> Result<(ConversationDto, bool), AppError> {
    if requester_id == other_user_id {
        return Err(AppError::Validation(
            "cannot start a direct conversation with yourself".into(),
        ));
    }

    let other = UserRepository::new(pool)
        .find_by_id(other_user_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let conversations = ConversationRepository::new(pool);
    let (conversation, is_new) = match conversations
        .find_direct_between(requester_id, other_user_id)
        .await?
    {
        Some(existing) => (existing, false),
        None => {
            let created = conversations
                .create_direct(
                    namphar_vc_common::new_id(),
                    requester_id,
                    [requester_id, other_user_id],
                )
                .await?;
            (created, true)
        }
    };

    Ok((
        ConversationDto {
            id: conversation.id,
            kind: conversation.kind,
            name: conversation.name,
            server_id: conversation.server_id,
            created_at: conversation.created_at,
            last_message_at: None,
            unread_count: 0,
            other_user: Some(ConversationMemberDto {
                id: other.id,
                username: other.username,
                display_name: other.display_name,
            }),
        },
        is_new,
    ))
}

/// Lists every conversation `user_id` belongs to, most-recently-active
/// first, with unread counts.
pub async fn list_conversations(
    pool: &PgPool,
    user_id: Id,
) -> Result<Vec<ConversationDto>, AppError> {
    let summaries = ConversationRepository::new(pool)
        .list_for_user(user_id)
        .await?;
    Ok(summaries.into_iter().map(to_conversation_dto).collect())
}

/// Posts a message and returns it alongside the user IDs of every other
/// conversation member — the caller fans the resulting `message.created`
/// event out to exactly those recipients.
pub async fn send_message(
    pool: &PgPool,
    conversation_id: Id,
    sender_id: Id,
    body: &str,
) -> Result<(MessageDto, Vec<Id>), AppError> {
    let body = body.trim();
    if body.is_empty() {
        return Err(AppError::Validation(
            "message body must not be empty".into(),
        ));
    }

    let conversations = ConversationRepository::new(pool);
    if !conversations.is_member(conversation_id, sender_id).await? {
        return Err(AppError::Forbidden);
    }

    let message = MessageRepository::new(pool)
        .create(
            namphar_vc_common::new_id(),
            conversation_id,
            sender_id,
            body,
        )
        .await?;

    let recipients = conversations
        .member_ids(conversation_id)
        .await?
        .into_iter()
        .filter(|id| *id != sender_id)
        .collect();

    Ok((to_message_dto(message), recipients))
}

/// Keyset-paginated message history for a conversation the caller must be a
/// member of (`docs/api/rest-api.md` §Messages).
pub async fn list_messages(
    pool: &PgPool,
    conversation_id: Id,
    requester_id: Id,
    limit: Option<u32>,
    before: Option<&str>,
) -> Result<Page<MessageDto>, AppError> {
    let conversations = ConversationRepository::new(pool);
    if !conversations
        .is_member(conversation_id, requester_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    let page_size = clamp_page_size(limit);
    let cursor = match before {
        Some(raw) if !raw.is_empty() => Some(
            Cursor::decode(raw)
                .ok_or_else(|| AppError::Validation("invalid pagination cursor".into()))?,
        ),
        _ => None,
    };

    let fetch_limit = i64::from(page_size) + 1;
    let mut rows = MessageRepository::new(pool)
        .list_before(
            conversation_id,
            cursor.map(|c| (c.created_at, c.id)),
            fetch_limit,
        )
        .await?;

    let truncated = rows.len() as u32 > page_size;
    rows.truncate(page_size as usize);
    let next_cursor = if truncated {
        rows.last().map(|m| {
            Cursor {
                created_at: m.created_at,
                id: m.id,
            }
            .encode()
        })
    } else {
        None
    };

    Ok(Page {
        items: rows.into_iter().map(to_message_dto).collect(),
        next_cursor,
    })
}

/// Outcome of recording a delivery/read receipt: who (if anyone) should be
/// notified that their message was delivered/read.
pub struct ReceiptOutcome {
    pub conversation_id: Id,
    pub author_id: Option<Id>,
}

pub async fn mark_receipt(
    pool: &PgPool,
    message_id: Id,
    user_id: Id,
    status: &str,
) -> Result<ReceiptOutcome, AppError> {
    let messages = MessageRepository::new(pool);
    let message = messages
        .find_by_id(message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    if !ConversationRepository::new(pool)
        .is_member(message.conversation_id, user_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    messages.upsert_receipt(message_id, user_id, status).await?;

    Ok(ReceiptOutcome {
        conversation_id: message.conversation_id,
        author_id: message.sender_id,
    })
}

/// Whether `user_id` may address `conversation_id` — used by the WS gateway
/// to authorize inbound frames (typing indicators) per-event, not just at
/// connection time (`docs/api/websocket-events.md` §5).
pub async fn is_member(pool: &PgPool, conversation_id: Id, user_id: Id) -> Result<bool, AppError> {
    Ok(ConversationRepository::new(pool)
        .is_member(conversation_id, user_id)
        .await?)
}

pub async fn member_ids(pool: &PgPool, conversation_id: Id) -> Result<Vec<Id>, AppError> {
    Ok(ConversationRepository::new(pool)
        .member_ids(conversation_id)
        .await?)
}

/// Reconnect/offline-sync catch-up: every message across every conversation
/// `user_id` belongs to, created after `since`, capped at `limit`. The
/// second element of the tuple is `true` when the result was truncated
/// (more events exist than the cap allows), signalling the caller to fall
/// back to REST catch-up instead of continuing to replay
/// (`docs/api/websocket-events.md` §7.4).
pub async fn catch_up(
    pool: &PgPool,
    user_id: Id,
    since: OffsetDateTime,
    limit: u32,
) -> Result<(Vec<MessageDto>, bool), AppError> {
    let fetch_limit = i64::from(limit) + 1;
    let mut rows = MessageRepository::new(pool)
        .list_since_for_user(user_id, since, fetch_limit)
        .await?;
    let truncated = rows.len() as u32 > limit;
    rows.truncate(limit as usize);
    Ok((rows.into_iter().map(to_message_dto).collect(), truncated))
}

fn to_conversation_dto(
    summary: namphar_vc_database::models::ConversationSummary,
) -> ConversationDto {
    let other_user = match (
        summary.other_user_id,
        summary.other_username,
        summary.other_display_name,
    ) {
        (Some(id), Some(username), Some(display_name)) => Some(ConversationMemberDto {
            id,
            username,
            display_name,
        }),
        _ => None,
    };

    ConversationDto {
        id: summary.id,
        kind: summary.kind,
        name: summary.name,
        server_id: summary.server_id,
        created_at: summary.created_at,
        last_message_at: summary.last_message_at,
        unread_count: summary.unread_count,
        other_user,
    }
}

fn to_message_dto(message: namphar_vc_database::models::Message) -> MessageDto {
    MessageDto {
        id: message.id,
        conversation_id: message.conversation_id,
        sender_id: message.sender_id,
        body: message.content,
        is_edited: message.edited_at.is_some(),
        created_at: message.created_at,
    }
}
