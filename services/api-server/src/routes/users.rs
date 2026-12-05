//! `docs/api/rest-api.md` §Users: looking up another user by exact username
//! (the Phase 2 "start a new direct conversation" flow), profile editing and
//! avatar upload for the caller themselves, and the public profile view.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use namphar_vc_common::Id;
use namphar_vc_core::{AppError, AppState};
use namphar_vc_database::repositories::{UserProfileRepository, UserRepository};
use namphar_vc_protocol::rest::user::{
    PublicUserDto, UpdateCurrentUserRequest, UserDto, UserLookupQuery,
};
use namphar_vc_users::AvatarStorage;

use crate::error::ApiError;
use crate::extractors::AuthUser;

pub async fn lookup_user(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(query): Query<UserLookupQuery>,
) -> Result<Json<PublicUserDto>, ApiError> {
    let user = UserRepository::new(&state.pool)
        .find_by_username_or_email(query.username.trim())
        .await
        .map_err(AppError::from)?
        .ok_or(AppError::NotFound)?;
    let profile = UserProfileRepository::new(&state.pool)
        .find(user.id)
        .await
        .map_err(AppError::from)?;

    Ok(Json(PublicUserDto {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
        avatar_url: profile.and_then(|p| p.avatar_url),
    }))
}

pub async fn get_current_user(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<UserDto>, ApiError> {
    let dto = namphar_vc_users::get_current_user(&state.pool, user.user_id).await?;
    Ok(Json(dto))
}

pub async fn update_current_user(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<UpdateCurrentUserRequest>,
) -> Result<Json<UserDto>, ApiError> {
    let dto = namphar_vc_users::update_current_user(&state.pool, user.user_id, body).await?;
    Ok(Json(dto))
}

pub async fn get_public_profile(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(user_id): Path<Id>,
) -> Result<Json<PublicUserDto>, ApiError> {
    let dto = namphar_vc_users::get_public_profile(&state.pool, user_id).await?;
    Ok(Json(dto))
}

/// Multipart upload: a single `file` field. Per-route body size limit is
/// applied via `DefaultBodyLimit::max(MAX_AVATAR_SIZE_BYTES)` in
/// `routes::build_router`, so an oversized body is rejected before this
/// handler even runs; the explicit size check in
/// `namphar_vc_users::update_avatar` is defense in depth.
pub async fn upload_avatar(
    State(state): State<AppState>,
    State(storage): State<Arc<dyn AvatarStorage>>,
    user: AuthUser,
    mut multipart: Multipart,
) -> Result<Json<UserDto>, ApiError> {
    let mut bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError(AppError::Validation("invalid multipart body".into())))?
    {
        if field.name() == Some("file") {
            bytes = Some(
                field
                    .bytes()
                    .await
                    .map_err(|_| ApiError(AppError::Validation("invalid multipart body".into())))?
                    .to_vec(),
            );
        }
    }

    let bytes =
        bytes.ok_or_else(|| ApiError(AppError::Validation("missing \"file\" field".into())))?;

    let dto = namphar_vc_users::update_avatar(&state.pool, storage.as_ref(), user.user_id, &bytes)
        .await?;
    Ok(Json(dto))
}

/// Serves previously-uploaded avatar bytes. Any authenticated user may view
/// any (non-deleted) user's avatar — it's a public-facing profile picture,
/// not conversation-scoped like a message attachment, so there's no
/// membership check to make here beyond "is logged in".
pub async fn get_avatar(
    State(storage): State<Arc<dyn AvatarStorage>>,
    _user: AuthUser,
    Path(file_name): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let (bytes, content_type) =
        namphar_vc_users::get_avatar_bytes(storage.as_ref(), &file_name).await?;

    let headers = [
        (header::CONTENT_TYPE, content_type.to_string()),
        (header::CONTENT_DISPOSITION, "inline".to_string()),
    ];

    Ok((headers, bytes))
}
