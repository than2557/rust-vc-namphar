use rusttalk_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Public-facing user representation. Never includes `password_hash`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserDto {
    pub id: Id,
    pub username: String,
    pub email: String,
    pub display_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateCurrentUserRequest {
    pub display_name: Option<String>,
}
