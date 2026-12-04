use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// A conversation as listed in `GET /conversations`. For a direct
/// conversation, `other_user` identifies the counterpart so the client can
/// render a name/avatar without a follow-up request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationDto {
    pub id: Id,
    pub kind: String,
    pub name: Option<String>,
    pub server_id: Option<Id>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_message_at: Option<OffsetDateTime>,
    pub unread_count: i64,
    pub other_user: Option<ConversationMemberDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationMemberDto {
    pub id: Id,
    pub username: String,
    pub display_name: String,
}

/// Only direct conversations are supported in Phase 2; group conversations
/// (`kind: "group"`, `member_ids.len() > 1`) are Phase 5 work
/// (`docs/roadmap.md`).
#[derive(Debug, Clone, Deserialize)]
pub struct CreateConversationRequest {
    pub kind: String,
    pub member_ids: Vec<Id>,
}
