use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use namphar_vc_core::AppState;
use serde_json::{Value, json};

/// `GET /health` — liveness/readiness probe. Verifies the database pool can
/// actually serve a query, not just that the process is running.
pub async fn health(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "status": "ok", "database": "connected" })),
        ),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(
                json!({ "status": "degraded", "database": "unreachable", "error": err.to_string() }),
            ),
        ),
    }
}
