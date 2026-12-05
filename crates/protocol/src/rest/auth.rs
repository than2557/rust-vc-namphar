use serde::{Deserialize, Serialize};

use super::user::UserDto;

#[derive(Debug, Clone, Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoginRequest {
    pub username_or_email: String,
    pub password: String,
    /// Optional client-supplied device metadata, used to create/update a
    /// `devices` row for this session.
    pub device_name: Option<String>,
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LogoutRequest {
    /// When `true`, revokes every active session for the account instead of
    /// just the caller's own ("log out everywhere").
    #[serde(default)]
    pub all_devices: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuthResponse {
    pub user: UserDto,
    pub access_token: String,
    pub refresh_token: String,
    /// Access token lifetime, in seconds, from issuance.
    pub expires_in: i64,
}
