//! Connection pooling, migrations and repositories for PostgreSQL via SQLx.
//!
//! Queries are compile-time checked against the schema in `../../migrations`
//! (see the workspace-root `.sqlx` — generated via `cargo sqlx prepare
//! --workspace` — for the offline query cache that lets every crate using
//! `sqlx::query!`/`query_as!` build without a live database).

pub mod models;
pub mod repositories;

use sqlx::postgres::{PgPool, PgPoolOptions};

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("database connection failed: {0}")]
    Connect(#[source] sqlx::Error),
    #[error("migration failed: {0}")]
    Migrate(#[source] sqlx::migrate::MigrateError),
    #[error(transparent)]
    Query(#[from] sqlx::Error),
}

/// Creates a bounded connection pool. `max_connections` is intentionally
/// capped (never unbounded) so a traffic spike cannot exhaust Postgres'
/// own connection limit.
pub async fn create_pool(database_url: &str) -> Result<PgPool, DatabaseError> {
    PgPoolOptions::new()
        .max_connections(10)
        .connect(database_url)
        .await
        .map_err(DatabaseError::Connect)
}

/// Runs all pending migrations from the workspace-root `migrations/`
/// directory. The SQL is embedded into the binary at compile time, so no
/// migrations directory needs to exist alongside the running binary.
pub async fn run_migrations(pool: &PgPool) -> Result<(), DatabaseError> {
    sqlx::migrate!("../../migrations")
        .run(pool)
        .await
        .map_err(DatabaseError::Migrate)
}
