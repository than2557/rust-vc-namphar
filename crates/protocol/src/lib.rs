//! DTOs shared across backend crates: REST request/response bodies and the
//! WebSocket event envelope. These are the wire contracts described in
//! `docs/api/rest-api.md` and `docs/api/websocket-events.md`.

pub mod rest;
pub mod ws;

/// Formats a timestamp as RFC-3339 (`docs/api/rest-api.md` — Conventions).
///
/// `time::OffsetDateTime`'s *default* `Serialize` impl (the one used when a
/// value is dropped into `serde_json::json!()` rather than through a
/// struct field annotated `#[serde(with = "time::serde::rfc3339")]`) is an
/// internal, non-RFC3339 representation. Any handler building a WebSocket
/// envelope payload by hand (instead of serializing a DTO whose fields
/// already carry that annotation) must go through this helper instead of
/// embedding an `OffsetDateTime` directly in a `json!()` call.
pub fn rfc3339(timestamp: time::OffsetDateTime) -> String {
    timestamp
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}
