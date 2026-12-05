use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDto {
    pub id: Id,
    pub conversation_id: Id,
    pub sender_id: Option<Id>,
    pub body: Option<String>,
    pub is_edited: bool,
    pub is_deleted: bool,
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
pub struct EditMessageRequest {
    pub body: String,
}
