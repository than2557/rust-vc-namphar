mod error;
mod extractors;
mod routes;

use std::sync::Arc;

use rusttalk_config::AppConfig;
use rusttalk_core::AppState;
use rusttalk_security::JwtKeys;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // In development, `.env` populates the environment; in production this
    // is a no-op and real environment variables / secrets are used instead.
    let _ = dotenvy::dotenv();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = AppConfig::from_env()?;
    let bind_address = config.bind_address.clone();

    let pool = rusttalk_database::create_pool(&config.database_url).await?;
    rusttalk_database::run_migrations(&pool).await?;
    tracing::info!("database migrations applied");

    let jwt_keys = JwtKeys::from_secret(config.jwt_secret.as_bytes())
        .map_err(|_| "JWT_SECRET must not be empty")?;

    let state = AppState {
        pool,
        jwt_keys,
        config: Arc::new(config),
        connections: Arc::new(rusttalk_signaling::ConnectionRegistry::new()),
    };

    let app = routes::build_router(state);

    let listener = tokio::net::TcpListener::bind(&bind_address).await?;
    tracing::info!(address = %bind_address, "rusttalk-api-server listening");
    axum::serve(listener, app).await?;

    Ok(())
}
