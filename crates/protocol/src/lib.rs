//! DTOs shared across backend crates: REST request/response bodies and the
//! WebSocket event envelope. These are the wire contracts described in
//! `docs/api/rest-api.md` and `docs/api/websocket-events.md`.

pub mod rest;
pub mod ws;
