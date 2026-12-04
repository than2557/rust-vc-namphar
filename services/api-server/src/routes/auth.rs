use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use namphar_vc_core::AppState;
use namphar_vc_protocol::rest::auth::{
    AuthResponse, LoginRequest, RefreshRequest, RegisterRequest,
};
use namphar_vc_protocol::rest::user::UserDto;
use time::Duration;

use crate::error::ApiError;
use crate::extractors::AuthUser;

fn client_ip(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or(s).trim().to_string())
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

pub async fn register(
    State(state): State<AppState>,
    Json(body): Json<RegisterRequest>,
) -> Result<Json<UserDto>, ApiError> {
    let user = namphar_vc_auth::register(&state.pool, body).await?;
    Ok(Json(user))
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    let response = namphar_vc_auth::login(
        &state.pool,
        &state.jwt_keys,
        Duration::seconds(state.config.access_token_ttl_seconds),
        Duration::seconds(state.config.refresh_token_ttl_seconds),
        body,
        user_agent(&headers).as_deref(),
        client_ip(&headers).as_deref(),
    )
    .await?;
    Ok(Json(response))
}

pub async fn refresh(
    State(state): State<AppState>,
    Json(body): Json<RefreshRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    let response = namphar_vc_auth::refresh(
        &state.pool,
        &state.jwt_keys,
        Duration::seconds(state.config.access_token_ttl_seconds),
        Duration::seconds(state.config.refresh_token_ttl_seconds),
        body,
    )
    .await?;
    Ok(Json(response))
}

pub async fn logout(State(state): State<AppState>, user: AuthUser) -> Result<StatusCode, ApiError> {
    namphar_vc_auth::logout(&state.pool, user.session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn me(State(state): State<AppState>, user: AuthUser) -> Result<Json<UserDto>, ApiError> {
    let dto = namphar_vc_auth::current_user(&state.pool, user.user_id).await?;
    Ok(Json(dto))
}
