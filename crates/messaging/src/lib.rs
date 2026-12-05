//! Conversation and message business logic (Phase 2 — Real-time Messaging;
//! group conversations added in Phase 5 — Complete Messaging Features).
//!
//! Mirrors the shape of `crates/auth`: this crate owns the *rules*
//! (membership checks, keyset pagination, receipt bookkeeping); it knows
//! nothing about HTTP or WebSocket transport. `services/api-server` maps
//! these calls onto the `/api/v1/conversations`/`/messages` REST routes
//! (`docs/api/rest-api.md`) and uses the `Vec<Id>` recipient lists returned
//! here to fan events out via `crates/signaling`.
//!
//! Direct (1:1) and group conversations share the same `conversations`/
//! `conversation_members` tables and the same message-sending/history path —
//! membership is membership regardless of `kind`. Attachments, reactions,
//! edit/delete, and search are still Phase 5 work in progress
//! (`docs/roadmap.md`).

use std::collections::{HashMap, HashSet};

use namphar_vc_common::Id;
use namphar_vc_common::pagination::{Cursor, Page, clamp_page_size};
use namphar_vc_core::AppError;
use namphar_vc_database::repositories::{
    ConversationRepository, MessageRepository, ServerRepository, UserRepository,
};
use namphar_vc_protocol::rest::conversation::{
    ConversationDto, ConversationMemberDto, ConversationMembershipDto,
};
use namphar_vc_protocol::rest::message::{AttachmentDto, MessageDto, ReactionDto};
use sqlx::PgPool;
use time::OffsetDateTime;

/// Allow-list of attachment MIME types (`docs/security/security-model.md`
/// §8) — matched against the *sniffed* type (actual file bytes via
/// `infer`), never the client-supplied `Content-Type` or filename
/// extension alone.
pub const ALLOWED_ATTACHMENT_MIME_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "audio/mpeg",
    "audio/ogg",
    "audio/wav",
    "video/mp4",
    "video/webm",
    "application/pdf",
    "text/plain",
];

/// MIME types safe to render `Content-Disposition: inline` for (so a chat
/// client can preview them directly) — a stricter sub-list of
/// `ALLOWED_ATTACHMENT_MIME_TYPES`. Everything else is served as a forced
/// download, per the "non-executable path/content-disposition posture"
/// requirement in `docs/security/security-model.md` §8.
pub const INLINE_SAFE_ATTACHMENT_MIME_TYPES: &[&str] =
    &["image/png", "image/jpeg", "image/gif", "image/webp"];

pub const MAX_ATTACHMENT_SIZE_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_ATTACHMENTS_PER_MESSAGE: i64 = 10;

/// Abstracts *where* attachment bytes are persisted so `crates/messaging`'s
/// business logic (validation, authorization, DB bookkeeping) stays
/// testable without real filesystem I/O — same DI pattern as
/// `namphar_vc_voice::SfuAdapter`. `services/api-server` wires in the real
/// local-filesystem implementation; tests inject an in-memory fake.
#[async_trait::async_trait]
pub trait AttachmentStorage: Send + Sync {
    /// Persists `bytes` under a server-generated name (the implementation
    /// must never use caller-provided data for the resulting path/filename —
    /// see the no-path-traversal requirement in
    /// `docs/security/security-model.md` §8) and returns the opaque
    /// `storage_path` to record in `message_attachments.storage_path`.
    async fn save(&self, bytes: &[u8], extension: &str) -> std::io::Result<String>;

    /// Reads back previously-saved bytes by `storage_path`.
    async fn read(&self, storage_path: &str) -> std::io::Result<Vec<u8>>;
}

/// Conversation roles, in `docs/database/erd.md`'s `conversation_members.role`
/// sense, that may manage group membership (add/remove members other than
/// themselves). Mirrors Phase 4's inline `servers.owner_id` ownership check
/// rather than standing up the full `roles`/`role_permissions` RBAC tables
/// (`crates/security` has no permission-check helpers yet) — sufficient for
/// this phase's single "who can manage this group" question.
const MANAGE_MEMBERS_ROLES: [&str; 2] = ["owner", "admin"];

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
            member_count: 2,
            other_user: Some(ConversationMemberDto {
                id: other.id,
                username: other.username,
                display_name: other.display_name,
            }),
        },
        is_new,
    ))
}

/// Creates a new group conversation owned by `requester_id`, who is added
/// with the `'owner'` role; every id in `member_ids` (deduplicated, and with
/// `requester_id` itself filtered out) is added as `'member'`. When
/// `server_id` is given, `requester_id` must already be a member of that
/// server (`docs/database/erd.md` §3/§6) — this is a server-scoped group
/// conversation, not a standalone one.
pub async fn create_group_conversation(
    pool: &PgPool,
    requester_id: Id,
    name: &str,
    server_id: Option<Id>,
    member_ids: &[Id],
) -> Result<ConversationDto, AppError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Validation(
            "a group conversation requires a non-empty name".into(),
        ));
    }

    let deduped: Vec<Id> = member_ids
        .iter()
        .copied()
        .filter(|id| *id != requester_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if deduped.is_empty() {
        return Err(AppError::Validation(
            "a group conversation requires at least one other member".into(),
        ));
    }

    if let Some(server_id) = server_id
        && !ServerRepository::new(pool)
            .is_member(server_id, requester_id)
            .await?
    {
        return Err(AppError::Forbidden);
    }

    let users = UserRepository::new(pool);
    for member_id in &deduped {
        users
            .find_by_id(*member_id)
            .await?
            .ok_or(AppError::NotFound)?;
    }

    let conversation = ConversationRepository::new(pool)
        .create_group(
            namphar_vc_common::new_id(),
            requester_id,
            name,
            server_id,
            &deduped,
        )
        .await?;

    Ok(ConversationDto {
        id: conversation.id,
        kind: conversation.kind,
        name: conversation.name,
        server_id: conversation.server_id,
        created_at: conversation.created_at,
        last_message_at: None,
        unread_count: 0,
        member_count: (deduped.len() + 1) as i64,
        other_user: None,
    })
}

/// A single conversation's detail, for `GET /conversations/{id}`. Returns
/// `Forbidden` for a non-member rather than `NotFound`, so a caller can't use
/// this endpoint to probe which conversation ids exist.
pub async fn get_conversation(
    pool: &PgPool,
    conversation_id: Id,
    requester_id: Id,
) -> Result<ConversationDto, AppError> {
    let conversations = ConversationRepository::new(pool);
    if !conversations
        .is_member(conversation_id, requester_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }
    let conversation = conversations
        .find_by_id(conversation_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let member_count = conversations.member_count(conversation_id).await?;

    Ok(ConversationDto {
        id: conversation.id,
        kind: conversation.kind,
        name: conversation.name,
        server_id: conversation.server_id,
        created_at: conversation.created_at,
        last_message_at: None,
        unread_count: 0,
        member_count,
        other_user: None,
    })
}

/// Lists every member of `conversation_id`, for a caller who must already be
/// a member.
pub async fn list_members(
    pool: &PgPool,
    conversation_id: Id,
    requester_id: Id,
) -> Result<Vec<ConversationMembershipDto>, AppError> {
    let conversations = ConversationRepository::new(pool);
    if !conversations
        .is_member(conversation_id, requester_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }
    let rows = conversations.list_members(conversation_id).await?;
    Ok(rows
        .into_iter()
        .map(|m| ConversationMembershipDto {
            user_id: m.user_id,
            username: m.username,
            role: m.role,
            joined_at: m.joined_at,
        })
        .collect())
}

/// Adds `target_user_id` to a group conversation. Only an `'owner'` or
/// `'admin'` member may add others. Returns the new membership alongside the
/// full post-add member id list, for the caller to fan out
/// `conversation.member_added` to.
pub async fn add_member(
    pool: &PgPool,
    conversation_id: Id,
    requester_id: Id,
    target_user_id: Id,
) -> Result<(ConversationMembershipDto, Vec<Id>), AppError> {
    let conversations = ConversationRepository::new(pool);
    let conversation = conversations
        .find_by_id(conversation_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if conversation.kind != "group" {
        return Err(AppError::Validation(
            "only group conversations support adding members".into(),
        ));
    }

    let requester_role = conversations
        .member_role(conversation_id, requester_id)
        .await?
        .ok_or(AppError::Forbidden)?;
    if !MANAGE_MEMBERS_ROLES.contains(&requester_role.as_str()) {
        return Err(AppError::Forbidden);
    }

    if conversations
        .member_role(conversation_id, target_user_id)
        .await?
        .is_some()
    {
        return Err(AppError::Conflict(
            "user is already a member of this conversation".into(),
        ));
    }

    UserRepository::new(pool)
        .find_by_id(target_user_id)
        .await?
        .ok_or(AppError::NotFound)?;

    conversations
        .add_member(conversation_id, target_user_id)
        .await?;

    let members = conversations.list_members(conversation_id).await?;
    let added = members
        .iter()
        .find(|m| m.user_id == target_user_id)
        .cloned()
        .expect("just-inserted member row");
    let recipients = members.iter().map(|m| m.user_id).collect();

    Ok((
        ConversationMembershipDto {
            user_id: added.user_id,
            username: added.username,
            role: added.role,
            joined_at: added.joined_at,
        },
        recipients,
    ))
}

/// Removes `target_user_id` from a group conversation — either the member
/// leaving themselves, or an `'owner'`/`'admin'` removing someone else
/// (never the owner, who can only leave voluntarily). Returns the full
/// pre-removal member id list (including `target_user_id`, so they're told
/// too) for the caller to fan out `conversation.member_removed` to.
pub async fn remove_member(
    pool: &PgPool,
    conversation_id: Id,
    requester_id: Id,
    target_user_id: Id,
) -> Result<Vec<Id>, AppError> {
    let conversations = ConversationRepository::new(pool);
    let conversation = conversations
        .find_by_id(conversation_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if conversation.kind != "group" {
        return Err(AppError::Validation(
            "only group conversations support removing members".into(),
        ));
    }

    let target_role = conversations
        .member_role(conversation_id, target_user_id)
        .await?
        .ok_or(AppError::NotFound)?;

    if requester_id != target_user_id {
        let requester_role = conversations
            .member_role(conversation_id, requester_id)
            .await?
            .ok_or(AppError::Forbidden)?;
        if !MANAGE_MEMBERS_ROLES.contains(&requester_role.as_str()) || target_role == "owner" {
            return Err(AppError::Forbidden);
        }
    }

    let recipients = conversations.member_ids(conversation_id).await?;
    conversations
        .remove_member(conversation_id, target_user_id)
        .await?;

    Ok(recipients)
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

    Ok((to_message_dto(message, Vec::new(), Vec::new()), recipients))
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

    let message_ids: Vec<Id> = rows.iter().map(|m| m.id).collect();
    let mut reactions_by_message =
        reactions_by_message_map(pool, &message_ids, requester_id).await?;
    let mut attachments_by_message = attachments_by_message_map(pool, &message_ids).await?;

    Ok(Page {
        items: rows
            .into_iter()
            .map(|m| {
                let reactions = reactions_by_message.remove(&m.id).unwrap_or_default();
                let attachments = attachments_by_message.remove(&m.id).unwrap_or_default();
                to_message_dto(m, reactions, attachments)
            })
            .collect(),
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

/// Whether `user_id` may edit/delete a message they didn't author:
/// `'owner'`/`'admin'` in the message's conversation — the same
/// `MANAGE_MEMBERS_ROLES` precedent as group-membership management, since
/// `crates/security` has no general permission-check helpers yet. Always
/// false for a direct conversation, where both members hold `'member'`.
async fn can_moderate_message(
    conversations: &ConversationRepository<'_>,
    conversation_id: Id,
    user_id: Id,
) -> Result<bool, AppError> {
    Ok(conversations
        .member_role(conversation_id, user_id)
        .await?
        .is_some_and(|role| MANAGE_MEMBERS_ROLES.contains(&role.as_str())))
}

/// Edits a message's body. Only the author, or an `'owner'`/`'admin'` of the
/// conversation, may edit it. Returns the updated message alongside every
/// *other* conversation member, to fan `message.updated` out to — matching
/// `send_message`'s recipient convention (the actor already has the
/// authoritative result from this call's own return value).
pub async fn edit_message(
    pool: &PgPool,
    message_id: Id,
    requester_id: Id,
    body: &str,
) -> Result<(MessageDto, Vec<Id>), AppError> {
    let body = body.trim();
    if body.is_empty() {
        return Err(AppError::Validation(
            "message body must not be empty".into(),
        ));
    }

    let messages = MessageRepository::new(pool);
    let message = messages
        .find_by_id(message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let conversations = ConversationRepository::new(pool);
    let is_author = message.sender_id == Some(requester_id);
    if !is_author
        && !can_moderate_message(&conversations, message.conversation_id, requester_id).await?
    {
        return Err(AppError::Forbidden);
    }

    let updated = messages.update_content(message_id, body).await?;
    let recipients = conversations
        .member_ids(message.conversation_id)
        .await?
        .into_iter()
        .filter(|id| *id != requester_id)
        .collect();

    let reactions = reactions_for_one(pool, message_id, requester_id).await?;
    let attachments = MessageRepository::new(pool)
        .attachments_for_messages(&[message_id])
        .await?
        .into_iter()
        .map(to_attachment_dto)
        .collect();
    Ok((to_message_dto(updated, reactions, attachments), recipients))
}

/// Soft-deletes a message. Same author-or-moderator authorization as
/// `edit_message`. Returns the now-tombstoned message alongside every other
/// conversation member, to fan `message.deleted` out to.
pub async fn delete_message(
    pool: &PgPool,
    message_id: Id,
    requester_id: Id,
) -> Result<(MessageDto, Vec<Id>), AppError> {
    let messages = MessageRepository::new(pool);
    let message = messages
        .find_by_id(message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let conversations = ConversationRepository::new(pool);
    let is_author = message.sender_id == Some(requester_id);
    if !is_author
        && !can_moderate_message(&conversations, message.conversation_id, requester_id).await?
    {
        return Err(AppError::Forbidden);
    }

    let deleted = messages.soft_delete(message_id).await?;
    let recipients = conversations
        .member_ids(message.conversation_id)
        .await?
        .into_iter()
        .filter(|id| *id != requester_id)
        .collect();

    // `to_message_dto` blanks `reactions`/`attachments` for a deleted message
    // anyway (same as it blanks `body`), so there's no need to fetch them here.
    Ok((to_message_dto(deleted, Vec::new(), Vec::new()), recipients))
}

/// Full-text search across every message in every conversation `user_id`
/// belongs to — the same authorization boundary as `list_messages`/
/// `catch_up` (`docs/roadmap.md` Phase 5: "within conversations the caller
/// is a member of, respecting the same authorization boundary as history
/// fetches"). An empty/whitespace-only query returns no results rather than
/// erroring, since there's nothing meaningful to search for.
pub async fn search_messages(
    pool: &PgPool,
    user_id: Id,
    query: &str,
    limit: Option<u32>,
) -> Result<Vec<MessageDto>, AppError> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }

    let limit = clamp_page_size(limit);
    let rows = MessageRepository::new(pool)
        .search(user_id, query, i64::from(limit))
        .await?;

    let message_ids: Vec<Id> = rows.iter().map(|m| m.id).collect();
    let mut reactions_by_message = reactions_by_message_map(pool, &message_ids, user_id).await?;
    let mut attachments_by_message = attachments_by_message_map(pool, &message_ids).await?;

    Ok(rows
        .into_iter()
        .map(|m| {
            let reactions = reactions_by_message.remove(&m.id).unwrap_or_default();
            let attachments = attachments_by_message.remove(&m.id).unwrap_or_default();
            to_message_dto(m, reactions, attachments)
        })
        .collect())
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

    let message_ids: Vec<Id> = rows.iter().map(|m| m.id).collect();
    let mut reactions_by_message = reactions_by_message_map(pool, &message_ids, user_id).await?;
    let mut attachments_by_message = attachments_by_message_map(pool, &message_ids).await?;

    let items = rows
        .into_iter()
        .map(|m| {
            let reactions = reactions_by_message.remove(&m.id).unwrap_or_default();
            let attachments = attachments_by_message.remove(&m.id).unwrap_or_default();
            to_message_dto(m, reactions, attachments)
        })
        .collect();
    Ok((items, truncated))
}

/// Reaction counts (grouped by emoji, with `me` relative to `viewer_id`) for
/// a batch of messages in one query — used wherever a page of messages is
/// returned, so `MessageDto.reactions` never costs an N+1.
async fn reactions_by_message_map(
    pool: &PgPool,
    message_ids: &[Id],
    viewer_id: Id,
) -> Result<HashMap<Id, Vec<ReactionDto>>, AppError> {
    let rows = MessageRepository::new(pool)
        .reactions_for_messages(message_ids, viewer_id)
        .await?;
    let mut map: HashMap<Id, Vec<ReactionDto>> = HashMap::new();
    for row in rows {
        map.entry(row.message_id).or_default().push(ReactionDto {
            emoji: row.emoji,
            count: row.count,
            me: row.me,
        });
    }
    Ok(map)
}

/// Attachments for a batch of messages, grouped by `message_id` — same
/// batching rationale as `reactions_by_message_map`.
async fn attachments_by_message_map(
    pool: &PgPool,
    message_ids: &[Id],
) -> Result<HashMap<Id, Vec<AttachmentDto>>, AppError> {
    let rows = MessageRepository::new(pool)
        .attachments_for_messages(message_ids)
        .await?;
    let mut map: HashMap<Id, Vec<AttachmentDto>> = HashMap::new();
    for row in rows {
        map.entry(row.message_id)
            .or_default()
            .push(to_attachment_dto(row));
    }
    Ok(map)
}

fn to_attachment_dto(attachment: namphar_vc_database::models::MessageAttachment) -> AttachmentDto {
    AttachmentDto {
        id: attachment.id,
        file_name: attachment.file_name,
        content_type: attachment.content_type,
        size_bytes: attachment.size_bytes,
    }
}

async fn reactions_for_one(
    pool: &PgPool,
    message_id: Id,
    viewer_id: Id,
) -> Result<Vec<ReactionDto>, AppError> {
    Ok(reactions_by_message_map(pool, &[message_id], viewer_id)
        .await?
        .remove(&message_id)
        .unwrap_or_default())
}

/// Outcome of toggling a reaction: the conversation + message it belongs to
/// (for the WS broadcast's `conversation_id` scoping) and the emoji's new
/// total count, alongside every *other* conversation member to fan
/// `message.reaction_added`/`message.reaction_removed` out to — same
/// recipient convention as `send_message`/`edit_message`.
pub struct ReactionOutcome {
    pub conversation_id: Id,
    pub message_id: Id,
    pub emoji: String,
    pub count: i64,
}

/// Adds a reaction to a message the caller must be a member of the
/// conversation for. Idempotent: reacting with an emoji you already used on
/// this message is a no-op (not an error), matching the REST doc's
/// documented behavior (`docs/api/rest-api.md` §Messages).
pub async fn add_reaction(
    pool: &PgPool,
    message_id: Id,
    user_id: Id,
    emoji: &str,
) -> Result<(ReactionOutcome, Vec<Id>), AppError> {
    let emoji = emoji.trim();
    if emoji.is_empty() {
        return Err(AppError::Validation("emoji must not be empty".into()));
    }

    let messages = MessageRepository::new(pool);
    let message = messages
        .find_by_id(message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let conversations = ConversationRepository::new(pool);
    if !conversations
        .is_member(message.conversation_id, user_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    let count = messages.add_reaction(message_id, user_id, emoji).await?;
    let recipients = conversations
        .member_ids(message.conversation_id)
        .await?
        .into_iter()
        .filter(|id| *id != user_id)
        .collect();

    Ok((
        ReactionOutcome {
            conversation_id: message.conversation_id,
            message_id,
            emoji: emoji.to_string(),
            count,
        },
        recipients,
    ))
}

/// Removes the caller's own reaction from a message (a no-op if it wasn't
/// there). Same membership check as `add_reaction`; unlike message
/// edit/delete there is no moderator override — a reaction is purely
/// personal, so only its own author can remove it.
pub async fn remove_reaction(
    pool: &PgPool,
    message_id: Id,
    user_id: Id,
    emoji: &str,
) -> Result<(ReactionOutcome, Vec<Id>), AppError> {
    let emoji = emoji.trim();
    if emoji.is_empty() {
        return Err(AppError::Validation("emoji must not be empty".into()));
    }

    let messages = MessageRepository::new(pool);
    let message = messages
        .find_by_id(message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let conversations = ConversationRepository::new(pool);
    if !conversations
        .is_member(message.conversation_id, user_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    let count = messages.remove_reaction(message_id, user_id, emoji).await?;
    let recipients = conversations
        .member_ids(message.conversation_id)
        .await?
        .into_iter()
        .filter(|id| *id != user_id)
        .collect();

    Ok((
        ReactionOutcome {
            conversation_id: message.conversation_id,
            message_id,
            emoji: emoji.to_string(),
            count,
        },
        recipients,
    ))
}

/// Outcome of a successful attachment upload: the conversation + message it
/// belongs to (for the WS broadcast's `conversation_id` scoping) and the new
/// attachment, alongside every *other* conversation member to fan
/// `message.attachment_added` out to — same recipient convention as
/// `send_message`/`add_reaction`.
pub struct AttachmentOutcome {
    pub conversation_id: Id,
    pub message_id: Id,
    pub attachment: AttachmentDto,
}

/// Uploads and attaches a file to an already-existing message. Author-only —
/// no moderator override, since attaching a file is an act of composing
/// one's own message rather than a moderation action (same reasoning as why
/// reactions have no moderator override).
///
/// Validates `bytes.len()` against `MAX_ATTACHMENT_SIZE_BYTES`, sniffs the
/// *actual file bytes'* MIME type via `infer` — never trusting a
/// client-supplied `Content-Type` header or filename extension — against
/// `ALLOWED_ATTACHMENT_MIME_TYPES`, and enforces
/// `MAX_ATTACHMENTS_PER_MESSAGE` per message (`docs/security/security-model.md`
/// §8).
pub async fn add_attachment(
    pool: &PgPool,
    storage: &dyn AttachmentStorage,
    message_id: Id,
    requester_id: Id,
    file_name: &str,
    bytes: &[u8],
) -> Result<(AttachmentOutcome, Vec<Id>), AppError> {
    if bytes.is_empty() {
        return Err(AppError::Validation("attachment must not be empty".into()));
    }
    if bytes.len() > MAX_ATTACHMENT_SIZE_BYTES {
        return Err(AppError::PayloadTooLarge(format!(
            "attachment exceeds the {MAX_ATTACHMENT_SIZE_BYTES}-byte limit"
        )));
    }

    // `infer` sniffs binary magic numbers only — there's no signature for
    // plain text, so it returns `None` for every `.txt`-like upload. Without
    // this fallback, `text/plain` could never actually be reached despite
    // being on `ALLOWED_ATTACHMENT_MIME_TYPES`.
    let (content_type, extension): (&str, &str) = match infer::get(bytes) {
        Some(sniffed) => (sniffed.mime_type(), sniffed.extension()),
        None if looks_like_plain_text(bytes) => ("text/plain", "txt"),
        None => return Err(AppError::Validation("unrecognized file type".into())),
    };
    if !ALLOWED_ATTACHMENT_MIME_TYPES.contains(&content_type) {
        return Err(AppError::Validation(format!(
            "attachment type \"{content_type}\" is not allowed"
        )));
    }

    let messages = MessageRepository::new(pool);
    let message = messages
        .find_by_id(message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    if message.sender_id != Some(requester_id) {
        return Err(AppError::Forbidden);
    }

    if messages.attachment_count(message_id).await? >= MAX_ATTACHMENTS_PER_MESSAGE {
        return Err(AppError::Validation(
            "message already has the maximum number of attachments".into(),
        ));
    }

    let storage_path = storage
        .save(bytes, extension)
        .await
        .map_err(|err| AppError::Internal(Box::new(err)))?;

    let row = messages
        .add_attachment(
            namphar_vc_common::new_id(),
            message_id,
            &sanitize_file_name(file_name),
            content_type,
            bytes.len() as i64,
            &storage_path,
        )
        .await?;

    let recipients = ConversationRepository::new(pool)
        .member_ids(message.conversation_id)
        .await?
        .into_iter()
        .filter(|id| *id != requester_id)
        .collect();

    Ok((
        AttachmentOutcome {
            conversation_id: message.conversation_id,
            message_id,
            attachment: to_attachment_dto(row),
        },
        recipients,
    ))
}

/// Enough information for the route handler to stream an attachment's bytes
/// back with the correct response headers.
pub struct AttachmentDownload {
    pub file_name: String,
    pub content_type: String,
    pub storage_path: String,
}

/// Authorizes and resolves an attachment download: the requester must be a
/// member of the conversation the owning message belongs to. A tombstoned
/// (soft-deleted) message's attachments are not downloadable, same as they're
/// hidden from `MessageDto.attachments`.
pub async fn get_attachment_for_download(
    pool: &PgPool,
    attachment_id: Id,
    requester_id: Id,
) -> Result<AttachmentDownload, AppError> {
    let messages = MessageRepository::new(pool);
    let attachment = messages
        .find_attachment(attachment_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let message = messages
        .find_by_id(attachment.message_id)
        .await?
        .ok_or(AppError::NotFound)?;

    if !ConversationRepository::new(pool)
        .is_member(message.conversation_id, requester_id)
        .await?
    {
        return Err(AppError::Forbidden);
    }

    Ok(AttachmentDownload {
        file_name: attachment.file_name,
        content_type: attachment.content_type,
        storage_path: attachment.storage_path,
    })
}

/// Whether `bytes` look like plain text: valid UTF-8 with no NUL bytes and no
/// control characters other than the common whitespace ones. Used only as a
/// fallback when `infer` finds no binary signature — see its call site.
fn looks_like_plain_text(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|s| {
        s.chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
    })
}

/// Strips directory components and clamps length — defense in depth even
/// though `file_name` is never used to construct the actual storage path
/// (`storage_path` is always server-generated; see `AttachmentStorage::save`).
fn sanitize_file_name(file_name: &str) -> String {
    let base = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .trim();
    let base = if base.is_empty() { "file" } else { base };
    base.chars().take(255).collect()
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
        member_count: summary.member_count,
        other_user,
    }
}

fn to_message_dto(
    message: namphar_vc_database::models::Message,
    reactions: Vec<ReactionDto>,
    attachments: Vec<AttachmentDto>,
) -> MessageDto {
    let is_deleted = message.deleted_at.is_some();
    MessageDto {
        id: message.id,
        conversation_id: message.conversation_id,
        sender_id: message.sender_id,
        // Redundant with the repository already clearing `content` on
        // delete, but keeps this DTO correct even if a future caller feeds
        // it a row read some other way.
        body: if is_deleted { None } else { message.content },
        is_edited: message.edited_at.is_some(),
        is_deleted,
        // A tombstone shows neither body, reactions, nor attachments — same
        // reasoning as blanking `body` above, even though the rows aren't
        // purged until the retention-window cleanup job hard-deletes the
        // message itself (`docs/database/erd.md` §7).
        reactions: if is_deleted { Vec::new() } else { reactions },
        attachments: if is_deleted { Vec::new() } else { attachments },
        created_at: message.created_at,
    }
}
