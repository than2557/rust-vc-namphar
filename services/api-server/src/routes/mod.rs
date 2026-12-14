pub mod auth;
pub mod conversations;
pub mod health;
pub mod notifications;
pub mod users;
pub mod voice;
pub mod ws;

use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, FromRef};
use axum::routing::{get, post};
use namphar_vc_core::AppState;
use namphar_vc_messaging::{AttachmentStorage, MAX_ATTACHMENT_SIZE_BYTES};
use namphar_vc_users::{AvatarStorage, MAX_AVATAR_SIZE_BYTES};
use namphar_vc_voice::SfuAdapter;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use crate::error::ApiError;

/// The composed router state: `AppState` plus the Phase 4 SFU adapter and
/// the Phase 5 attachment storage backend. Kept separate from `AppState`
/// itself (rather than adding fields there) so `crates/core` never needs to
/// depend on `crates/voice`/`crates/messaging`'s storage trait — see
/// `services/api-server/src/extractors.rs`'s doc comment on `AuthUser`.
#[derive(Clone)]
pub struct ApiState {
    pub app: AppState,
    pub sfu: Arc<dyn SfuAdapter>,
    pub attachments: Arc<dyn AttachmentStorage>,
    pub avatars: Arc<dyn AvatarStorage>,
}

impl FromRef<ApiState> for AppState {
    fn from_ref(state: &ApiState) -> Self {
        state.app.clone()
    }
}

impl FromRef<ApiState> for Arc<dyn SfuAdapter> {
    fn from_ref(state: &ApiState) -> Self {
        state.sfu.clone()
    }
}

impl FromRef<ApiState> for Arc<dyn AttachmentStorage> {
    fn from_ref(state: &ApiState) -> Self {
        state.attachments.clone()
    }
}

impl FromRef<ApiState> for Arc<dyn AvatarStorage> {
    fn from_ref(state: &ApiState) -> Self {
        state.avatars.clone()
    }
}

pub fn build_router(
    state: AppState,
    sfu: Arc<dyn SfuAdapter>,
    attachments: Arc<dyn AttachmentStorage>,
    avatars: Arc<dyn AvatarStorage>,
) -> Router {
    let cors = build_cors(&state);
    let api_state = ApiState {
        app: state,
        sfu,
        attachments,
        avatars,
    };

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
            "/conversations/{conversation_id}",
            get(conversations::get_conversation),
        )
        .route(
            "/conversations/{conversation_id}/members",
            get(conversations::list_members).post(conversations::add_member),
        )
        .route(
            "/conversations/{conversation_id}/members/{user_id}",
            axum::routing::delete(conversations::remove_member),
        )
        .route(
            "/conversations/{conversation_id}/messages",
            get(conversations::list_messages).post(conversations::send_message),
        )
        .route("/messages/search", get(conversations::search_messages))
        .route(
            "/messages/{message_id}",
            axum::routing::patch(conversations::edit_message).delete(conversations::delete_message),
        )
        .route(
            "/messages/{message_id}/reactions",
            post(conversations::add_reaction),
        )
        .route(
            "/messages/{message_id}/reactions/{emoji}",
            axum::routing::delete(conversations::remove_reaction),
        )
        .route(
            "/messages/{message_id}/attachments",
            post(conversations::add_attachment)
                .layer(DefaultBodyLimit::max(MAX_ATTACHMENT_SIZE_BYTES)),
        )
        .route(
            "/attachments/{attachment_id}",
            get(conversations::download_attachment),
        )
        .route("/users/lookup", get(users::lookup_user))
        .route(
            "/users/me",
            get(users::get_current_user).patch(users::update_current_user),
        )
        .route(
            "/users/me/avatar",
            post(users::upload_avatar).layer(DefaultBodyLimit::max(MAX_AVATAR_SIZE_BYTES)),
        )
        .route("/users/{user_id}", get(users::get_public_profile))
        .route("/avatars/{file_name}", get(users::get_avatar))
        .route("/notifications", get(notifications::list_notifications))
        .route(
            "/notifications/unread-count",
            get(notifications::unread_count),
        )
        .route(
            "/notifications/read-all",
            post(notifications::mark_all_read),
        )
        .route(
            "/notifications/preferences",
            get(notifications::get_preferences).patch(notifications::update_preferences),
        )
        .route(
            "/notifications/{notification_id}/read",
            post(notifications::mark_read),
        )
        .route("/voice/calls", post(voice::place_call))
        .route("/voice/calls/{call_id}/accept", post(voice::accept_call))
        .route("/voice/calls/{call_id}/reject", post(voice::reject_call))
        .route("/voice/calls/{call_id}/end", post(voice::end_call))
        .route("/voice/ice-servers", get(voice::get_ice_servers))
        .route(
            "/servers",
            get(voice::list_servers).post(voice::create_server),
        )
        .route(
            "/servers/{server_id}",
            get(voice::get_server).delete(voice::delete_server),
        )
        .route("/servers/{server_id}/join", post(voice::join_server))
        .route("/servers/{server_id}/channels", post(voice::create_channel))
        .route(
            "/voice/channels/{channel_id}",
            axum::routing::delete(voice::delete_channel),
        )
        .route(
            "/voice/channels/{channel_id}/join",
            post(voice::join_channel),
        )
        .route(
            "/voice/channels/{channel_id}/leave",
            post(voice::leave_channel),
        )
        .route(
            "/voice/channels/{channel_id}/token",
            post(voice::mint_channel_token),
        )
        .route(
            "/voice/channels/{channel_id}/kick",
            post(voice::kick_participant),
        );

    Router::new()
        .route("/health", get(health::health))
        .route("/ws", get(ws::ws_handler))
        .nest("/api/v1", v1)
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .with_state(api_state)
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

/// Maps a multipart-parsing failure onto the right `AppError`, preserving
/// axum's own `MultipartError::status()` distinction (`413` when the body
/// exceeds `DefaultBodyLimit`, `400`-ish otherwise) instead of collapsing
/// every multipart error into a generic `422 validation_error`
/// (`docs/security/security-model.md` §8 documents the oversized-upload
/// case as `413 payload_too_large`).
pub(crate) fn multipart_error(err: axum::extract::multipart::MultipartError) -> ApiError {
    if err.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
        ApiError(namphar_vc_core::AppError::PayloadTooLarge(err.body_text()))
    } else {
        ApiError(namphar_vc_core::AppError::Validation(err.body_text()))
    }
}
