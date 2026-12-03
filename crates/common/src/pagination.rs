//! Keyset ("cursor") pagination helpers.
//!
//! Offset pagination (`LIMIT n OFFSET m`) degrades badly on large, frequently
//! inserted tables such as `messages`, and loading an entire conversation
//! history into memory is explicitly disallowed by the project spec. Callers
//! page backwards from a `(created_at, id)` cursor instead.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::Id;

/// Opaque pagination cursor, serialized as base64(created_at_unix_nanos:id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub created_at: OffsetDateTime,
    pub id: Id,
}

impl Cursor {
    pub fn encode(&self) -> String {
        use base64::Engine;
        let raw = format!("{}:{}", self.created_at.unix_timestamp_nanos(), self.id);
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw)
    }

    pub fn decode(value: &str) -> Option<Self> {
        use base64::Engine;
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(value)
            .ok()?;
        let raw = String::from_utf8(raw).ok()?;
        let (nanos, id) = raw.split_once(':')?;
        let nanos: i128 = nanos.parse().ok()?;
        let created_at = OffsetDateTime::from_unix_timestamp_nanos(nanos).ok()?;
        let id = id.parse().ok()?;
        Some(Self { created_at, id })
    }
}

/// A single page of keyset-paginated results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

/// Clamp a client-supplied page size to a sane, bounded range.
pub fn clamp_page_size(requested: Option<u32>) -> u32 {
    const DEFAULT: u32 = 50;
    const MAX: u32 = 200;
    requested.unwrap_or(DEFAULT).clamp(1, MAX)
}
