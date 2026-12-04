use namphar_vc_common::Id;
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

/// A minimal, privacy-safe user representation for looking up *another*
/// user (e.g. to start a direct conversation) — deliberately excludes
/// `email`. The full `GET /users/{id}` / `GET /users/search` surface from
/// `docs/api/rest-api.md` is Phase 5 work; this is a small, pragmatic
/// stand-in scoped to exactly what Phase 2's "start a DM" UI flow needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicUserDto {
    pub id: Id,
    pub username: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserLookupQuery {
    pub username: String,
}
