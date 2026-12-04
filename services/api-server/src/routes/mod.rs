pub mod auth;
pub mod conversations;
pub mod health;
pub mod users;
pub mod voice;
pub mod ws;

use axum::Router;
use axum::routing::{get, post};
use namphar_vc_core::AppState;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

pub fn build_router(state: AppState) -> Router {
    let cors = build_cors(&state);

    let v1 = Router::new()
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/refresh", post(auth::refresh))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route(
            "/conversations",
            get(conversations::list_conversations).post(conversations::create_conversation),
        )
        .route(
            "/conversations/{conversation_id}/messages",
            get(conversations::list_messages).post(conversations::send_message),
        )
        .route("/users/lookup", get(users::lookup_user))
        .route("/voice/calls", post(voice::place_call))
        .route("/voice/calls/{call_id}/accept", post(voice::accept_call))
        .route("/voice/calls/{call_id}/reject", post(voice::reject_call))
        .route("/voice/calls/{call_id}/end", post(voice::end_call))
        .route("/voice/ice-servers", get(voice::get_ice_servers));

    Router::new()
        .route("/health", get(health::health))
        .route("/ws", get(ws::ws_handler))
        .nest("/api/v1", v1)
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .with_state(state)
}

fn build_cors(state: &AppState) -> CorsLayer {
    use axum::http::{HeaderValue, Method};

    let origins: Vec<HeaderValue> = state
        .config
        .cors_allowed_origins
        .iter()
        .filter_map(|o| o.parse().ok())
        .collect();

    let mut layer = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
        ]);

    layer = if origins.is_empty() {
        layer
    } else {
        layer.allow_origin(origins)
    };

    layer
}
