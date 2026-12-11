//! Shared backend wiring: the unified application error type and the
//! `AppState` handed to every Axum handler. Kept deliberately decoupled from
//! `axum` itself (that mapping lives in `services/api-server`) so this crate
//! stays usable from anything that composes the backend, not just HTTP.

use std::sync::Arc;

use namphar_vc_config::AppConfig;
use namphar_vc_database::DatabaseError;
use namphar_vc_security::SecurityError;
use sqlx::PgPool;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("resource not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("invalid request: {0}")]
    Validation(String),
    /// The request body/query string couldn't even be parsed into the
    /// expected shape (invalid JSON syntax, wrong `Content-Type`, etc.) —
    /// distinct from `Validation`, which is for a well-formed request that
    /// fails a semantic check (`docs/api/rest-api.md`'s error-code table:
    /// `400 malformed_request` vs `422 validation_error`).
    #[error("malformed request: {0}")]
    BadRequest(String),
    /// A well-formed request that is semantically invalid, with a stable
    /// machine-readable code distinct from `Validation`'s fixed
    /// `"validation_error"` code (e.g. `"already_in_call"` —
    /// `docs/api/rest-api.md` §Voice).
    #[error("unprocessable: {1}")]
    UnprocessableEntity(&'static str, String),
    /// An upload exceeds the configured size cap (`docs/security/security-model.md`
    /// §8) — distinct from `Validation` so it maps to `413 Payload Too Large`
    /// instead of `422`.
    #[error("payload too large: {0}")]
    PayloadTooLarge(String),
    /// A per-IP or per-account quota (`docs/security/security-model.md` §5)
    /// was exceeded; the duration is how long the caller should wait before
    /// retrying, surfaced as a `Retry-After` header.
    #[error("rate limited, retry after {0:?}")]
    RateLimited(std::time::Duration),
    #[error("internal error")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl From<DatabaseError> for AppError {
    fn from(err: DatabaseError) -> Self {
        match err {
            DatabaseError::Query(inner) => inner.into(),
            other => AppError::Internal(Box::new(other)),
        }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(err: sqlx::Error) -> Self {
        match &err {
            sqlx::Error::RowNotFound => AppError::NotFound,
            sqlx::Error::Database(db_err) if db_err.is_unique_violation() => {
                AppError::Conflict("a resource with this value already exists".to_string())
            }
            _ => AppError::Internal(Box::new(err)),
        }
    }
}

impl From<SecurityError> for AppError {
    fn from(err: SecurityError) -> Self {
        match err {
            SecurityError::Password(_) => AppError::Unauthorized,
            SecurityError::Token(_) => AppError::Unauthorized,
        }
    }
}

/// Shared state injected into every Axum handler via `State<AppState>`.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub jwt_keys: namphar_vc_security::JwtKeys,
    pub config: Arc<AppConfig>,
    pub connections: Arc<namphar_vc_signaling::ConnectionRegistry>,
    pub rate_limiters: Arc<namphar_vc_security::RateLimiters>,
}
