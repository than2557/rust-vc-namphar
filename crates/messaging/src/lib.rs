//! Conversation and message business logic.
//!
//! **Status: not yet implemented.** This crate is scaffolded now (Phase 0)
//! so its dependency graph and crate boundary are fixed, but the actual
//! conversation/message read-write logic, keyset-paginated history, typing
//! indicators and read receipts are built in Phase 2 (see `docs/roadmap.md`).
//! Nothing here should be called by `services/api-server` yet.

#[derive(Debug, thiserror::Error)]
pub enum MessagingError {
    #[error("messaging is not yet implemented (Phase 2)")]
    NotImplemented,
}
