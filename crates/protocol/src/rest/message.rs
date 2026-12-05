use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReactionDto {
    pub emoji: String,
    pub count: i64,
    /// Whether the requesting user is among the reactors — per-viewer, so
    /// never cached/broadcast as-is across users.
    pub me: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentDto {
    pub id: Id,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDto {
    pub id: Id,
    pub conversation_id: Id,
    pub sender_id: Option<Id>,
    pub body: Option<String>,
    pub is_edited: bool,
    pub is_deleted: bool,
    #[serde(default)]
    pub reactions: Vec<ReactionDto>,
    #[serde(default)]
    pub attachments: Vec<AttachmentDto>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateMessageRequest {
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageHistoryQuery {
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub before: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageSearchQuery {
    pub q: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EditMessageRequest {
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AddReactionRequest {
    pub emoji: String,
}

/// Response shape for `POST`/`DELETE /messages/{id}/reactions` — the
/// emoji's new total count after the toggle (`docs/api/rest-api.md`
/// §Messages).
#[derive(Debug, Clone, Serialize)]
pub struct ReactionCountDto {
    pub message_id: Id,
    pub emoji: String,
    pub count: i64,
}
