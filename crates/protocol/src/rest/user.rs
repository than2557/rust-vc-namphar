use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Full profile representation of the authenticated caller themselves
/// (`GET`/`PATCH /users/me`). Never includes `password_hash`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserDto {
    pub id: Id,
    pub username: String,
    pub email: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub bio: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Partial update for `PATCH /users/me`. An absent field is left untouched;
/// sending an empty string for `bio` clears it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpdateCurrentUserRequest {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
}

/// A privacy-safe public profile view — used for both `GET /users/{id}`
/// and the `GET /users/lookup` stand-in the "start a DM" flow uses.
/// Deliberately excludes `email`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicUserDto {
    pub id: Id,
    pub username: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserLookupQuery {
    pub username: String,
}
