use axum::RequestPartsExt;
use axum::extract::{FromRef, FromRequestParts};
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

/// Generic over the router's state type `S` (rather than `AppState`
/// directly) via the standard Axum substate pattern, so this extractor also
/// works on `routes::ApiState` — the composed state that additionally
/// carries `Arc<dyn SfuAdapter>` for the Phase 4 voice-channel routes.
impl<S> FromRequestParts<S> for AuthUser
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app_state = AppState::from_ref(state);

        let TypedHeader(Authorization(bearer)) = parts
            .extract::<TypedHeader<Authorization<Bearer>>>()
            .await
            .map_err(|_| ApiError(namphar_vc_core::AppError::Unauthorized))?;

        let claims = jwt::verify_access_token(&app_state.jwt_keys, bearer.token())
            .map_err(|_| ApiError(namphar_vc_core::AppError::Unauthorized))?;

        Ok(AuthUser {
            user_id: claims.sub,
            session_id: claims.sid,
        })
    }
}
