//! Row types mapped directly from the `identity` domain tables. Only the
//! columns needed by Phase 1 (auth) are modeled so far; later phases add
//! models for messaging, voice and administration as those features land.

use rusttalk_common::Id;
use time::OffsetDateTime;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct User {
    pub id: Id,
    pub username: String,
    pub email: String,
    pub password_hash: String,
    pub display_name: String,
    pub is_active: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Device {
    pub id: Id,
    pub user_id: Id,
    pub name: String,
    pub platform: String,
    pub push_token: Option<String>,
    pub last_seen_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserSession {
    pub id: Id,
    pub user_id: Id,
    pub device_id: Option<Id>,
    pub refresh_token_hash: String,
    pub current_access_token_id: Option<Id>,
    pub user_agent: Option<String>,
    pub ip_address: Option<String>,
    pub expires_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}
