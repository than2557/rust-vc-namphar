//! Shared, dependency-light utilities used across the Namphar VC backend crates.

pub mod pagination;
pub mod time_util;

/// All domain identifiers are plain UUIDs (v4). A newtype wrapper per entity
/// was considered and rejected: it added call-site friction without catching
/// real bugs, since SQLx already enforces column types at compile time.
pub type Id = uuid::Uuid;

/// Generates a new random identifier for a newly created entity.
pub fn new_id() -> Id {
    uuid::Uuid::new_v4()
}
