//! A single, deliberately minimal endpoint: looking up another user by exact
//! username, scoped to exactly what the Phase 2 "start a new direct
//! conversation" UI flow needs. The full Users domain (profile editing,
//! public profile view, fuzzy search) is Phase 5 work
//! (`docs/roadmap.md`, `docs/api/rest-api.md` §Users).

use axum::Json;
use axum::extract::{Query, State};
use namphar_vc_core::{AppError, AppState};
use namphar_vc_database::repositories::UserRepository;
use namphar_vc_protocol::rest::user::{PublicUserDto, UserLookupQuery};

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

    Ok(Json(PublicUserDto {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
    }))
}
