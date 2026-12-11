//! Authentication business logic: register, login, refresh, logout.
//!
//! This crate owns the *rules* (password hashing, token issuance, session
//! rotation); it knows nothing about HTTP. `services/api-server` maps these
//! calls onto the `/api/v1/auth/*` routes described in `docs/api/rest-api.md`.

use namphar_vc_core::AppError;
use namphar_vc_database::repositories::{
    DeviceRepository, SessionRepository, UserProfileRepository, UserRepository,
};
use namphar_vc_protocol::rest::auth::{
    AuthResponse, LoginRequest, RefreshRequest, RegisterRequest,
};
use namphar_vc_protocol::rest::user::UserDto;
use namphar_vc_security::{JwtKeys, jwt, password};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};

const MIN_PASSWORD_LEN: usize = 8;

fn validate_register(req: &RegisterRequest) -> Result<(), AppError> {
    if req.username.trim().len() < 3 {
        return Err(AppError::Validation(
            "username must be at least 3 characters".into(),
        ));
    }
    if !req
        .username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return Err(AppError::Validation(
            "username may only contain letters, numbers, '_' and '.'".into(),
        ));
    }
    if !req.email.contains('@') || req.email.len() < 3 {
        return Err(AppError::Validation("email is invalid".into()));
    }
    if req.password.len() < MIN_PASSWORD_LEN {
        return Err(AppError::Validation(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    if req.display_name.trim().is_empty() {
        return Err(AppError::Validation(
            "display_name must not be empty".into(),
        ));
    }
    Ok(())
}

pub async fn register(pool: &PgPool, req: RegisterRequest) -> Result<UserDto, AppError> {
    validate_register(&req)?;

    let users = UserRepository::new(pool);
    if users
        .find_by_username_or_email(&req.username)
        .await?
        .is_some()
        || users.find_by_username_or_email(&req.email).await?.is_some()
    {
        return Err(AppError::Conflict(
            "username or email is already registered".into(),
        ));
    }

    let password_hash =
        password::hash_password(&req.password).map_err(|e| AppError::Internal(Box::new(e)))?;

    let user = users
        .create(
            namphar_vc_common::new_id(),
            req.username.trim(),
            req.email.trim(),
            &password_hash,
            req.display_name.trim(),
        )
        .await?;

    to_user_dto(pool, user).await
}

pub async fn login(
    pool: &PgPool,
    jwt_keys: &JwtKeys,
    access_ttl: Duration,
    refresh_ttl: Duration,
    req: LoginRequest,
    user_agent: Option<&str>,
    ip_address: Option<&str>,
) -> Result<AuthResponse, AppError> {
    let users = UserRepository::new(pool);
    let user = users
        .find_by_username_or_email(&req.username_or_email)
        .await?
        .ok_or(AppError::Unauthorized)?;

    if !user.is_active {
        return Err(AppError::Unauthorized);
    }

    password::verify_password(&req.password, &user.password_hash)
        .map_err(|_| AppError::Unauthorized)?;

    let device_id = if let Some(device_name) = req.device_name.as_deref() {
        let devices = DeviceRepository::new(pool);
        let platform = req.platform.as_deref().unwrap_or("other");
        let device = devices
            .find_or_create(namphar_vc_common::new_id(), user.id, device_name, platform)
            .await?;
        Some(device.id)
    } else {
        None
    };

    let (access_token, refresh_token, expires_in) = issue_session(
        pool,
        jwt_keys,
        access_ttl,
        refresh_ttl,
        user.id,
        device_id,
        user_agent,
        ip_address,
    )
    .await?;

    Ok(AuthResponse {
        user: to_user_dto(pool, user).await?,
        access_token,
        refresh_token,
        expires_in,
    })
}

pub async fn refresh(
    pool: &PgPool,
    connections: &namphar_vc_signaling::ConnectionRegistry,
    jwt_keys: &JwtKeys,
    access_ttl: Duration,
    refresh_ttl: Duration,
    req: RefreshRequest,
) -> Result<AuthResponse, AppError> {
    let sessions = SessionRepository::new(pool);
    let users = UserRepository::new(pool);

    let incoming_hash = jwt::hash_refresh_token(&req.refresh_token);
    let session = match sessions.find_active_by_refresh_hash(&incoming_hash).await? {
        Some(session) => session,
        None => {
            // Not the current refresh token for any active session. If it's
            // the *previous* hash of some session, that token was already
            // rotated away and is being replayed — e.g. a stolen refresh
            // token used after the legitimate client already refreshed.
            // Treat this as compromise: revoke the whole session rather than
            // just rejecting the one request.
            if let Some(reused) = sessions.find_by_previous_hash(&incoming_hash).await? {
                tracing::warn!(
                    session_id = %reused.id,
                    user_id = %reused.user_id,
                    "refresh token reuse detected, revoking session"
                );
                sessions.revoke(reused.id).await?;
                notify_and_disconnect_session(connections, reused.user_id, reused.id).await;
            }
            return Err(AppError::Unauthorized);
        }
    };

    let user = users
        .find_by_id(session.user_id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !user.is_active {
        return Err(AppError::Unauthorized);
    }

    let (access_token, jti) = jwt::create_access_token(jwt_keys, user.id, session.id, access_ttl)
        .map_err(|e| AppError::Internal(Box::new(e)))?;
    let new_refresh = jwt::generate_refresh_token();
    let new_expires_at = OffsetDateTime::now_utc() + refresh_ttl;

    sessions
        .rotate(session.id, &new_refresh.hash, jti, new_expires_at)
        .await?;

    Ok(AuthResponse {
        user: to_user_dto(pool, user).await?,
        access_token,
        refresh_token: new_refresh.plaintext,
        expires_in: access_ttl.whole_seconds(),
    })
}

/// `all_devices` revokes every active session for `user_id` (log out
/// everywhere, `docs/security/security-model.md` §5) instead of just the
/// caller's own `session_id`. Either way, also force-closes any already-open
/// WS connection(s) tied to what was just revoked — a revoked session's
/// socket must drop promptly, not linger until its access token naturally
/// expires (`docs/security/security-model.md` §3.1).
pub async fn logout(
    pool: &PgPool,
    connections: &namphar_vc_signaling::ConnectionRegistry,
    user_id: namphar_vc_common::Id,
    session_id: namphar_vc_common::Id,
    all_devices: bool,
) -> Result<(), AppError> {
    let sessions = SessionRepository::new(pool);
    if all_devices {
        sessions.revoke_all_for_user(user_id).await?;
        let notice = namphar_vc_protocol::ws::Envelope::new(
            namphar_vc_protocol::ws::EventType::ConnectionError,
            None,
            serde_json::json!({
                "code": "session_revoked",
                "message": "logged out on all devices",
            }),
        );
        connections.send_to_user(user_id, notice).await;
        connections.disconnect_user(user_id).await;
    } else {
        sessions.revoke(session_id).await?;
        notify_and_disconnect_session(connections, user_id, session_id).await;
    }
    Ok(())
}

/// Sends a courtesy "why you're being disconnected" frame, then forces the
/// socket closed — shared by the explicit single-session logout path and the
/// refresh-token reuse-detection path above, which revoke the same way.
async fn notify_and_disconnect_session(
    connections: &namphar_vc_signaling::ConnectionRegistry,
    user_id: namphar_vc_common::Id,
    session_id: namphar_vc_common::Id,
) {
    let notice = namphar_vc_protocol::ws::Envelope::new(
        namphar_vc_protocol::ws::EventType::ConnectionError,
        None,
        serde_json::json!({
            "code": "session_revoked",
            "message": "this session has been revoked; please log in again",
        }),
    );
    connections.send_to_user(user_id, notice).await;
    connections.disconnect_session(user_id, session_id).await;
}

pub async fn current_user(
    pool: &PgPool,
    user_id: namphar_vc_common::Id,
) -> Result<UserDto, AppError> {
    let user = UserRepository::new(pool)
        .find_by_id(user_id)
        .await?
        .ok_or(AppError::NotFound)?;
    to_user_dto(pool, user).await
}

#[allow(clippy::too_many_arguments)]
async fn issue_session(
    pool: &PgPool,
    jwt_keys: &JwtKeys,
    access_ttl: Duration,
    refresh_ttl: Duration,
    user_id: namphar_vc_common::Id,
    device_id: Option<namphar_vc_common::Id>,
    user_agent: Option<&str>,
    ip_address: Option<&str>,
) -> Result<(String, String, i64), AppError> {
    let sessions = SessionRepository::new(pool);
    // The session id is generated client-side (not DB-assigned) specifically
    // so the access token's `sid` claim can be minted in the same pass as the
    // session row, with no placeholder-then-rotate round trip.
    let session_id = namphar_vc_common::new_id();

    let (access_token, jti) = jwt::create_access_token(jwt_keys, user_id, session_id, access_ttl)
        .map_err(|e| AppError::Internal(Box::new(e)))?;
    let refresh = jwt::generate_refresh_token();
    let expires_at = OffsetDateTime::now_utc() + refresh_ttl;

    sessions
        .create(
            session_id,
            user_id,
            device_id,
            &refresh.hash,
            jti,
            user_agent,
            ip_address,
            expires_at,
        )
        .await?;

    Ok((access_token, refresh.plaintext, access_ttl.whole_seconds()))
}

/// Fetches `user_id`'s `user_profiles` row (if any — Phase 5 profile editing
/// is optional, there's no row-per-user invariant) so every `UserDto` the
/// caller gets back — register, login, refresh, `GET /auth/me` — reflects
/// their actual `avatar_url`/`bio`, not a stale snapshot from account
/// creation.
async fn to_user_dto(
    pool: &PgPool,
    user: namphar_vc_database::models::User,
) -> Result<UserDto, AppError> {
    let profile = UserProfileRepository::new(pool).find(user.id).await?;
    Ok(UserDto {
        id: user.id,
        username: user.username,
        email: user.email,
        display_name: user.display_name,
        avatar_url: profile.as_ref().and_then(|p| p.avatar_url.clone()),
        bio: profile.and_then(|p| p.bio),
        created_at: user.created_at,
    })
}
