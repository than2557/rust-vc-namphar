use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;

/// A `notifications` row as listed in `GET /notifications`
/// (`docs/api/rest-api.md` §Notifications). `kind` is one of
/// `"mention" | "direct_message" | "call_missed"`; `payload` shape depends
/// on `kind` (see the doc).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationDto {
    pub id: Id,
    pub kind: String,
    pub payload: Value,
    #[serde(with = "time::serde::rfc3339::option")]
    pub read_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationPreferencesDto {
    pub mentions_enabled: bool,
    pub direct_messages_enabled: bool,
    pub calls_enabled: bool,
}

/// A partial update — omitted fields are left unchanged
/// (`PATCH /notifications/preferences`).
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateNotificationPreferencesRequest {
    #[serde(default)]
    pub mentions_enabled: Option<bool>,
    #[serde(default)]
    pub direct_messages_enabled: Option<bool>,
    #[serde(default)]
    pub calls_enabled: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotificationHistoryQuery {
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub before: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnreadCountDto {
    pub unread_count: i64,
}
