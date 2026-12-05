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
    pub member_count: i64,
    pub other_user: Option<ConversationMemberDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationMemberDto {
    pub id: Id,
    pub username: String,
    pub display_name: String,
}

/// A `conversation_members` row as listed in
/// `GET /conversations/{id}/members` (`docs/api/rest-api.md` §Conversations).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationMembershipDto {
    pub user_id: Id,
    pub username: String,
    pub role: String,
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: OffsetDateTime,
}

/// For `kind: "direct"`, `member_ids` must hold exactly one other user and
/// `name`/`server_id` are ignored. For `kind: "group"` (Phase 5), `name` is
/// required and `member_ids` holds every other initial member — the caller
/// is always added as the `'owner'`.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateConversationRequest {
    pub kind: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub server_id: Option<Id>,
    pub member_ids: Vec<Id>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AddConversationMemberRequest {
    pub user_id: Id,
}
