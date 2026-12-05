pub mod auth;
pub mod conversation;
pub mod error;
pub mod message;
pub mod notification;
pub mod user;
pub mod voice;

pub use error::{ErrorBody, ErrorResponse};

use serde::Serialize;

/// Wraps an unbounded (or small, non-paginated) list in the project's
/// standard `{"data": [...]}` list-response shape
/// (`docs/api/rest-api.md` — Conventions).
#[derive(Debug, Clone, Serialize)]
pub struct DataResponse<T> {
    pub data: Vec<T>,
}

/// Wraps a keyset-paginated list in the standard
/// `{"data": [...], "next_cursor": ...}` shape.
#[derive(Debug, Clone, Serialize)]
pub struct PagedResponse<T> {
    pub data: Vec<T>,
    pub next_cursor: Option<String>,
}
