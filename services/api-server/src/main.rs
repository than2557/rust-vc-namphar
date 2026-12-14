mod attachment_storage;
mod avatar_storage;
mod error;
mod extractors;
mod routes;

use std::sync::Arc;

use namphar_vc_config::AppConfig;
use namphar_vc_core::AppState;
use namphar_vc_security::JwtKeys;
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

    let pool = namphar_vc_database::create_pool(&config.database_url).await?;
    namphar_vc_database::run_migrations(&pool).await?;
    tracing::info!("database migrations applied");

    let jwt_keys = JwtKeys::from_secret(config.jwt_secret.as_bytes())
        .map_err(|_| "JWT_SECRET must not be empty")?;

    let sfu: Arc<dyn namphar_vc_voice::SfuAdapter> = match (
        &config.livekit_url,
        &config.livekit_api_key,
        &config.livekit_api_secret,
    ) {
        (Some(url), Some(key), Some(secret)) => {
            let internal_url = config.livekit_internal_url.as_deref().unwrap_or(url);
            Arc::new(namphar_vc_voice::LiveKitAdapter::new(
                url,
                internal_url,
                key,
                secret,
            ))
        }
        _ => {
            tracing::warn!(
                "LIVEKIT_URL/LIVEKIT_API_KEY/LIVEKIT_API_SECRET not fully configured — \
                     voice-channel routes will report an error until they are set"
            );
            Arc::new(namphar_vc_voice::UnconfiguredSfuAdapter)
        }
    };

    let attachments: Arc<dyn namphar_vc_messaging::AttachmentStorage> = Arc::new(
        attachment_storage::LocalFsAttachmentStorage::new(config.attachments_dir.clone())
            .await
            .map_err(|err| format!("failed to prepare attachments directory: {err}"))?,
    );

    let avatars: Arc<dyn namphar_vc_users::AvatarStorage> = Arc::new(
        avatar_storage::LocalFsAvatarStorage::new(config.avatars_dir.clone())
            .await
            .map_err(|err| format!("failed to prepare avatars directory: {err}"))?,
    );

    let state = AppState {
        pool,
        jwt_keys,
        config: Arc::new(config),
        connections: Arc::new(namphar_vc_signaling::ConnectionRegistry::new()),
        rate_limiters: Arc::new(namphar_vc_security::RateLimiters::default()),
    };

    let app = routes::build_router(state, sfu, attachments, avatars);

    let listener = tokio::net::TcpListener::bind(&bind_address).await?;
    tracing::info!(address = %bind_address, "namphar-vc-api-server listening");
    axum::serve(listener, app).await?;

    Ok(())
}
