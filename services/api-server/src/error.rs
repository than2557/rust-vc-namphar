use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use namphar_vc_core::AppError;
use namphar_vc_protocol::rest::ErrorResponse;

/// Maps the backend's transport-agnostic `AppError` onto HTTP status codes
/// and the project's consistent `{"error": {"code", "message"}}` body.
pub struct ApiError(pub AppError);

impl From<AppError> for ApiError {
    fn from(err: AppError) -> Self {
        Self(err)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let AppError::RateLimited(retry_after) = &self.0 {
            let retry_after_secs = retry_after.as_secs().max(1).to_string();
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(axum::http::header::RETRY_AFTER, retry_after_secs)],
                Json(ErrorResponse::new(
                    "rate_limited",
                    "too many requests, please slow down".to_string(),
                )),
            )
                .into_response();
        }

        let (status, code, message) = match &self.0 {
            AppError::NotFound => (StatusCode::NOT_FOUND, "not_found", self.0.to_string()),
            AppError::Conflict(_) => (StatusCode::CONFLICT, "conflict", self.0.to_string()),
            AppError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "invalid credentials or session".to_string(),
            ),
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                "forbidden",
                "you are not allowed to perform this action".to_string(),
            ),
            AppError::Validation(_) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation_error",
                self.0.to_string(),
            ),
            AppError::BadRequest(_) => (
                StatusCode::BAD_REQUEST,
                "malformed_request",
                self.0.to_string(),
            ),
            AppError::UnprocessableEntity(code, message) => {
                (StatusCode::UNPROCESSABLE_ENTITY, *code, message.clone())
            }
            AppError::PayloadTooLarge(_) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                self.0.to_string(),
            ),
            AppError::Internal(err) => {
                tracing::error!(error = %err, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "an unexpected error occurred".to_string(),
                )
            }
            // Handled by the early return above.
            AppError::RateLimited(_) => unreachable!(),
        };

        (status, Json(ErrorResponse::new(code, message))).into_response()
    }
}
