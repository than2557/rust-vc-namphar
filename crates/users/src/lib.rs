//! User profile business logic (Phase 5 — profile editing, avatar upload,
//! public profile view).
//!
//! Mirrors the shape of `crates/notifications`: pure business logic over a
//! `PgPool`-backed repository, no HTTP knowledge. `services/api-server` maps
//! these calls onto the `/api/v1/users/*` REST routes
//! (`docs/api/rest-api.md` §Users).

use namphar_vc_common::Id;
use namphar_vc_core::AppError;
use namphar_vc_database::models::{User, UserProfile};
use namphar_vc_database::repositories::{UserProfileRepository, UserRepository};
use namphar_vc_protocol::rest::user::{PublicUserDto, UpdateCurrentUserRequest, UserDto};
use sqlx::PgPool;

pub const MAX_DISPLAY_NAME_LEN: usize = 100;
pub const MAX_BIO_LEN: usize = 500;

/// Allow-list of avatar MIME types (`docs/security/security-model.md` §8) —
/// matched against the *sniffed* type (actual file bytes via `infer`), never
/// a client-supplied `Content-Type` or filename extension. Images only,
/// unlike `namphar_vc_messaging::ALLOWED_ATTACHMENT_MIME_TYPES` — an avatar
/// isn't a general attachment.
pub const ALLOWED_AVATAR_MIME_TYPES: &[&str] =
    &["image/png", "image/jpeg", "image/gif", "image/webp"];

pub const MAX_AVATAR_SIZE_BYTES: usize = 5 * 1024 * 1024;

/// Abstracts *where* avatar bytes are persisted so this crate's business
/// logic (validation, DB bookkeeping) stays testable without real
/// filesystem I/O — same DI pattern as
/// `namphar_vc_messaging::AttachmentStorage`/`namphar_vc_voice::SfuAdapter`.
/// `services/api-server` wires in the real local-filesystem implementation;
/// tests inject an in-memory fake.
#[async_trait::async_trait]
pub trait AvatarStorage: Send + Sync {
    /// Persists `bytes` under a server-generated name (the implementation
    /// must never use caller-provided data for the resulting path/filename —
    /// see the no-path-traversal requirement in
    /// `docs/security/security-model.md` §8) and returns that name, to be
    /// embedded in the servable `avatar_url`.
    async fn save(&self, bytes: &[u8], extension: &str) -> std::io::Result<String>;

    /// Reads back previously-saved bytes by the name `save` returned.
    async fn read(&self, file_name: &str) -> std::io::Result<Vec<u8>>;
}

pub async fn get_current_user(pool: &PgPool, user_id: Id) -> Result<UserDto, AppError> {
    let user = UserRepository::new(pool)
        .find_by_id(user_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let profile = UserProfileRepository::new(pool).find(user_id).await?;
    Ok(to_user_dto(user, profile))
}

fn validate_display_name(display_name: &str) -> Result<(), AppError> {
    if display_name.trim().is_empty() {
        return Err(AppError::Validation(
            "display_name must not be empty".into(),
        ));
    }
    if display_name.chars().count() > MAX_DISPLAY_NAME_LEN {
        return Err(AppError::Validation(format!(
            "display_name must be at most {MAX_DISPLAY_NAME_LEN} characters"
        )));
    }
    Ok(())
}

fn validate_bio(bio: &str) -> Result<(), AppError> {
    if bio.chars().count() > MAX_BIO_LEN {
        return Err(AppError::Validation(format!(
            "bio must be at most {MAX_BIO_LEN} characters"
        )));
    }
    Ok(())
}

/// Partial update (`PATCH /users/me`): a field absent from `req` is left
/// untouched; `bio: Some("")` clears it (there's no separate
/// present-vs-null wire distinction — same simplification already used by
/// `namphar_vc_notifications`' preference updates).
pub async fn update_current_user(
    pool: &PgPool,
    user_id: Id,
    req: UpdateCurrentUserRequest,
) -> Result<UserDto, AppError> {
    if let Some(display_name) = &req.display_name {
        validate_display_name(display_name)?;
    }
    if let Some(bio) = &req.bio {
        validate_bio(bio)?;
    }

    let users = UserRepository::new(pool);
    let user = match &req.display_name {
        Some(display_name) => users
            .update_display_name(user_id, display_name.trim())
            .await?
            .ok_or(AppError::NotFound)?,
        None => users.find_by_id(user_id).await?.ok_or(AppError::NotFound)?,
    };

    let profiles = UserProfileRepository::new(pool);
    let profile = match &req.bio {
        Some(bio) => Some(profiles.upsert_bio(user_id, Some(bio.trim())).await?),
        None => profiles.find(user_id).await?,
    };

    Ok(to_user_dto(user, profile))
}

/// Public profile lookup for another user (`GET /users/{id}`) — excludes
/// `email`, same privacy posture as `PublicUserDto`'s existing
/// `GET /users/lookup` usage.
pub async fn get_public_profile(pool: &PgPool, user_id: Id) -> Result<PublicUserDto, AppError> {
    let user = UserRepository::new(pool)
        .find_by_id(user_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let profile = UserProfileRepository::new(pool).find(user_id).await?;
    Ok(PublicUserDto {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
        avatar_url: profile.and_then(|p| p.avatar_url),
    })
}

/// Validates `bytes.len()` against `MAX_AVATAR_SIZE_BYTES`, sniffs the
/// *actual file bytes'* MIME type via `infer` — never a client-supplied
/// `Content-Type` header or filename extension — against
/// `ALLOWED_AVATAR_MIME_TYPES`, saves via `storage`, and records the
/// resulting servable URL on the caller's `user_profiles` row.
pub async fn update_avatar(
    pool: &PgPool,
    storage: &dyn AvatarStorage,
    user_id: Id,
    bytes: &[u8],
) -> Result<UserDto, AppError> {
    if bytes.is_empty() {
        return Err(AppError::Validation("avatar must not be empty".into()));
    }
    if bytes.len() > MAX_AVATAR_SIZE_BYTES {
        return Err(AppError::PayloadTooLarge(format!(
            "avatar exceeds the {MAX_AVATAR_SIZE_BYTES}-byte limit"
        )));
    }

    let sniffed =
        infer::get(bytes).ok_or_else(|| AppError::Validation("unrecognized file type".into()))?;
    let content_type = sniffed.mime_type();
    if !ALLOWED_AVATAR_MIME_TYPES.contains(&content_type) {
        return Err(AppError::Validation(format!(
            "avatar type \"{content_type}\" is not allowed"
        )));
    }

    let user = UserRepository::new(pool)
        .find_by_id(user_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let file_name = storage
        .save(bytes, sniffed.extension())
        .await
        .map_err(|err| AppError::Internal(Box::new(err)))?;
    // Relative to the API base the client already knows (`getApiBaseUrl()`
    // on the desktop client) — this app never hardcodes a public hostname,
    // see `crates/config`'s doc comment.
    let avatar_url = format!("/avatars/{file_name}");

    let profile = UserProfileRepository::new(pool)
        .upsert_avatar_url(user_id, &avatar_url)
        .await?;

    Ok(to_user_dto(user, Some(profile)))
}

/// Reads back a previously-saved avatar's bytes and its sniffed MIME type,
/// for `GET /avatars/{file_name}` to serve with the right `Content-Type`.
/// `file_name` is always one of our own server-generated names (embedded in
/// an `avatar_url` we handed out), never client-chosen path data — see
/// `AvatarStorage::save`'s doc comment.
pub async fn get_avatar_bytes(
    storage: &dyn AvatarStorage,
    file_name: &str,
) -> Result<(Vec<u8>, &'static str), AppError> {
    let bytes = storage
        .read(file_name)
        .await
        .map_err(|_| AppError::NotFound)?;
    let content_type = infer::get(&bytes)
        .map(|kind| kind.mime_type())
        .unwrap_or("application/octet-stream");
    Ok((bytes, content_type))
}

fn to_user_dto(user: User, profile: Option<UserProfile>) -> UserDto {
    UserDto {
        id: user.id,
        username: user.username,
        email: user.email,
        display_name: user.display_name,
        avatar_url: profile.as_ref().and_then(|p| p.avatar_url.clone()),
        bio: profile.and_then(|p| p.bio),
        created_at: user.created_at,
    }
}
