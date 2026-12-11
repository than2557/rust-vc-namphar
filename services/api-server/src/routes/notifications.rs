use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use namphar_vc_common::Id;
use namphar_vc_core::AppState;
use namphar_vc_protocol::rest::PagedResponse;
use namphar_vc_protocol::rest::notification::{
    NotificationDto, NotificationHistoryQuery, NotificationPreferencesDto, UnreadCountDto,
    UpdateNotificationPreferencesRequest,
};

use crate::error::ApiError;
use crate::extractors::{AppJson, AppQuery, AuthUser};

pub async fn list_notifications(
    State(state): State<AppState>,
    user: AuthUser,
    AppQuery(query): AppQuery<NotificationHistoryQuery>,
) -> Result<Json<PagedResponse<NotificationDto>>, ApiError> {
    let page = namphar_vc_notifications::list_notifications(
        &state.pool,
        user.user_id,
        query.limit,
        query.before.as_deref(),
    )
    .await?;
    Ok(Json(PagedResponse {
        data: page.items,
        next_cursor: page.next_cursor,
    }))
}

pub async fn unread_count(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<UnreadCountDto>, ApiError> {
    let unread_count = namphar_vc_notifications::unread_count(&state.pool, user.user_id).await?;
    Ok(Json(UnreadCountDto { unread_count }))
}

pub async fn mark_read(
    State(state): State<AppState>,
    user: AuthUser,
    Path(notification_id): Path<Id>,
) -> Result<Json<NotificationDto>, ApiError> {
    let notification =
        namphar_vc_notifications::mark_read(&state.pool, user.user_id, notification_id).await?;
    Ok(Json(notification))
}

pub async fn mark_all_read(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<StatusCode, ApiError> {
    namphar_vc_notifications::mark_all_read(&state.pool, user.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_preferences(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<NotificationPreferencesDto>, ApiError> {
    let prefs = namphar_vc_notifications::get_preferences(&state.pool, user.user_id).await?;
    Ok(Json(prefs))
}

pub async fn update_preferences(
    State(state): State<AppState>,
    user: AuthUser,
    AppJson(body): AppJson<UpdateNotificationPreferencesRequest>,
) -> Result<Json<NotificationPreferencesDto>, ApiError> {
    let prefs = namphar_vc_notifications::update_preferences(
        &state.pool,
        user.user_id,
        body.mentions_enabled,
        body.direct_messages_enabled,
        body.calls_enabled,
    )
    .await?;
    Ok(Json(prefs))
}
