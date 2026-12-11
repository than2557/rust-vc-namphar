use axum::RequestPartsExt;
use axum::extract::{FromRef, FromRequest, FromRequestParts, Query, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum_extra::TypedHeader;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use namphar_vc_common::Id;
use namphar_vc_core::{AppError, AppState};
use namphar_vc_database::repositories::SessionRepository;
use namphar_vc_security::jwt;
use serde::de::DeserializeOwned;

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

        // A signature- and expiry-valid JWT alone doesn't reflect
        // revocation: logout and refresh-token reuse detection revoke by
        // setting `user_sessions.revoked_at`, which this stateless token
        // knows nothing about (`docs/security/security-model.md` §3.1).
        let is_active = SessionRepository::new(&app_state.pool)
            .is_active(claims.sid)
            .await
            .map_err(|_| ApiError(namphar_vc_core::AppError::Unauthorized))?;
        if !is_active {
            return Err(ApiError(namphar_vc_core::AppError::Unauthorized));
        }

        Ok(AuthUser {
            user_id: claims.sub,
            session_id: claims.sid,
        })
    }
}

/// Maps an axum extractor rejection's own `status()`/`body_text()` (already
/// correct — `400` for malformed syntax, `413` for a body over
/// `DefaultBodyLimit`, `422` for a well-formed-but-wrong-shape body) onto
/// this API's documented `{"error":{"code","message"}}` envelope
/// (`docs/api/rest-api.md`'s error-code table), instead of the plain-text
/// body axum's own `IntoResponse` impl would otherwise return — a real
/// contract violation Phase 6's adversarial-input testing caught
/// (`docs/security/security-model.md` §6).
fn rejection_to_api_error(status: StatusCode, body_text: String) -> ApiError {
    ApiError(match status {
        StatusCode::PAYLOAD_TOO_LARGE => AppError::PayloadTooLarge(body_text),
        StatusCode::UNPROCESSABLE_ENTITY => AppError::Validation(body_text),
        _ => AppError::BadRequest(body_text),
    })
}

/// Drop-in replacement for `axum::Json` as a request extractor — identical
/// deserialization behavior, but failures go through
/// [`rejection_to_api_error`] rather than axum's default plain-text
/// rejection response.
pub struct AppJson<T>(pub T);

impl<S, T> FromRequest<S> for AppJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(rejection_to_api_error(
                rejection.status(),
                rejection.body_text(),
            )),
        }
    }
}

/// Drop-in replacement for `axum::extract::Query` as a request extractor —
/// see [`AppJson`].
pub struct AppQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for AppQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(rejection) => Err(rejection_to_api_error(
                rejection.status(),
                rejection.body_text(),
            )),
        }
    }
}
