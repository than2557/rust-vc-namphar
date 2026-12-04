use axum::RequestPartsExt;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum_extra::TypedHeader;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use namphar_vc_common::Id;
use namphar_vc_core::AppState;
use namphar_vc_security::jwt;

use crate::error::ApiError;

/// The authenticated principal for a request, extracted from a validated
/// `Authorization: Bearer <access_token>` header.
pub struct AuthUser {
    pub user_id: Id,
    pub session_id: Id,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let TypedHeader(Authorization(bearer)) = parts
            .extract::<TypedHeader<Authorization<Bearer>>>()
            .await
            .map_err(|_| ApiError(namphar_vc_core::AppError::Unauthorized))?;

        let claims = jwt::verify_access_token(&state.jwt_keys, bearer.token())
            .map_err(|_| ApiError(namphar_vc_core::AppError::Unauthorized))?;

        Ok(AuthUser {
            user_id: claims.sub,
            session_id: claims.sid,
        })
    }
}
