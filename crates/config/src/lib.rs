//! Environment-based configuration loading.
//!
//! Namphar VC never hardcodes server URLs, ports or secrets: everything here is
//! read from the process environment (optionally via a local `.env` file in
//! development), so the same binary can run self-hosted, in a private cloud,
//! or behind any reverse proxy, as required by the hosting architecture spec.

use std::env;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required environment variable: {0}")]
    MissingVar(&'static str),
    #[error("invalid value for environment variable {0}: {1}")]
    InvalidVar(&'static str, String),
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    /// Host/port the Axum server binds to, e.g. "0.0.0.0:8080".
    pub bind_address: String,
    /// Postgres connection string.
    pub database_url: String,
    /// Optional Redis connection string for presence/caching.
    pub redis_url: Option<String>,
    /// Secret used to sign/verify access-token JWTs (HS256).
    pub jwt_secret: String,
    /// Access token lifetime, in seconds.
    pub access_token_ttl_seconds: i64,
    /// Refresh token lifetime, in seconds.
    pub refresh_token_ttl_seconds: i64,
    /// LiveKit server URL handed to clients (wss://...).
    pub livekit_url: Option<String>,
    /// LiveKit URL the server itself uses for room-management API calls
    /// (`RoomClient`/Twirp) — distinct from `livekit_url` whenever clients
    /// and the server reach LiveKit through different hostnames, e.g. a
    /// Docker Compose deployment where clients dial the host-published port
    /// (`ws://localhost:7880`) but the server must use the internal service
    /// name (`http://livekit:7880`). Defaults to `livekit_url` when unset,
    /// which is correct whenever both are reachable the same way.
    pub livekit_internal_url: Option<String>,
    /// LiveKit API key (server-side only, never sent to the client).
    pub livekit_api_key: Option<String>,
    /// LiveKit API secret (server-side only, never sent to the client).
    pub livekit_api_secret: Option<String>,
    /// How long a minted LiveKit access token remains valid, in seconds —
    /// deliberately short (`docs/architecture/voice-architecture.md` §2.4:
    /// "on the order of tens of seconds to a few minutes"), since it only
    /// needs to survive the initial connection handshake.
    pub livekit_token_ttl_seconds: i64,
    /// Allowed CORS origins, comma-separated in the environment.
    pub cors_allowed_origins: Vec<String>,
    /// Coturn realm (must match `infrastructure/coturn/turnserver.conf`).
    pub turn_realm: String,
    /// Shared secret used to mint time-limited TURN credentials (Coturn's
    /// `static-auth-secret`, `use-auth-secret` REST API scheme). `None`
    /// disables TURN credential minting; clients fall back to STUN-only.
    pub turn_static_auth_secret: Option<String>,
    /// Public hostname/IP clients should dial for STUN/TURN — distinct from
    /// the Postgres-style internal `DATABASE_URL` style hosts, since this one
    /// is handed directly to the desktop client.
    pub turn_public_host: String,
    /// Coturn's `listening-port` (STUN/TURN over UDP/TCP).
    pub turn_listen_port: u16,
    /// Coturn's `tls-listening-port` (TURNS). `None` omits `turns:` URIs.
    pub turn_tls_port: Option<u16>,
    /// How long a minted TURN credential remains valid, in seconds.
    pub turn_credential_ttl_seconds: i64,
    /// Directory message attachments are saved to (created on startup if
    /// missing) — see `docs/security/security-model.md` §8.
    pub attachments_dir: String,
    /// Directory user avatar uploads are saved to (created on startup if
    /// missing) — same validation posture as `attachments_dir`, see
    /// `docs/security/security-model.md` §8.
    pub avatars_dir: String,
}

impl AppConfig {
    /// Loads configuration from the process environment. Call
    /// [`dotenvy::dotenv`] before this in development to populate the
    /// environment from a `.env` file; in production, real environment
    /// variables are used directly and no `.env` file should exist.
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            bind_address: env::var("BIND_ADDRESS").unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            database_url: require("DATABASE_URL")?,
            redis_url: env::var("REDIS_URL").ok(),
            jwt_secret: require("JWT_SECRET")?,
            access_token_ttl_seconds: parse_or("ACCESS_TOKEN_TTL_SECONDS", 15 * 60)?,
            refresh_token_ttl_seconds: parse_or("REFRESH_TOKEN_TTL_SECONDS", 30 * 24 * 60 * 60)?,
            livekit_url: env::var("LIVEKIT_URL").ok(),
            livekit_internal_url: env::var("LIVEKIT_INTERNAL_URL")
                .ok()
                .or_else(|| env::var("LIVEKIT_URL").ok()),
            livekit_api_key: env::var("LIVEKIT_API_KEY").ok(),
            livekit_api_secret: env::var("LIVEKIT_API_SECRET").ok(),
            livekit_token_ttl_seconds: parse_or("LIVEKIT_TOKEN_TTL_SECONDS", 60)?,
            cors_allowed_origins: env::var("CORS_ALLOWED_ORIGINS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            turn_realm: env::var("TURN_REALM").unwrap_or_else(|_| "namphar-vc.local".to_string()),
            turn_static_auth_secret: env::var("TURN_STATIC_AUTH_SECRET").ok(),
            turn_public_host: env::var("TURN_PUBLIC_HOST")
                .unwrap_or_else(|_| "localhost".to_string()),
            turn_listen_port: parse_or("TURN_LISTEN_PORT", 3478)? as u16,
            turn_tls_port: Some(parse_or("TURN_TLS_LISTENING_PORT", 5349)? as u16),
            turn_credential_ttl_seconds: parse_or("TURN_CREDENTIAL_TTL_SECONDS", 3600)?,
            attachments_dir: env::var("ATTACHMENTS_DIR")
                .unwrap_or_else(|_| "./data/attachments".to_string()),
            avatars_dir: env::var("AVATARS_DIR").unwrap_or_else(|_| "./data/avatars".to_string()),
        })
    }
}

fn require(key: &'static str) -> Result<String, ConfigError> {
    env::var(key).map_err(|_| ConfigError::MissingVar(key))
}

fn parse_or(key: &'static str, default: i64) -> Result<i64, ConfigError> {
    match env::var(key) {
        Ok(value) => value
            .parse()
            .map_err(|_| ConfigError::InvalidVar(key, value)),
        Err(_) => Ok(default),
    }
}
