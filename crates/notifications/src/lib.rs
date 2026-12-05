//! Notifications domain business logic (Phase 5 — Complete Messaging
//! Features; `docs/database/erd.md` §4).
//!
//! Mirrors the shape of `crates/messaging`/`crates/voice`: pure business
//! logic over `NotificationRepository`, no HTTP/WS knowledge.
//! `services/api-server` calls `notify_mention`/`notify_direct_message`/
//! `notify_missed_call` whenever a messaging or voice event that should
//! notify someone occurs, and fans the result out over WebSocket as
//! `notification.created` when a notification was actually created (`None`
//! when the recipient's `notification_preferences` suppress that kind).

use std::collections::HashSet;

use namphar_vc_common::Id;
use namphar_vc_common::pagination::{Cursor, Page, clamp_page_size};
use namphar_vc_core::AppError;
use namphar_vc_database::models::{Notification, NotificationPreferences};
use namphar_vc_database::repositories::NotificationRepository;
use namphar_vc_protocol::rest::notification::{NotificationDto, NotificationPreferencesDto};
use serde_json::json;
use sqlx::PgPool;

/// `notifications.kind` has no CHECK constraint in the schema — this is an
/// application-level contract, not an enforced one.
mod kind {
    pub const MENTION: &str = "mention";
    pub const DIRECT_MESSAGE: &str = "direct_message";
    pub const CALL_MISSED: &str = "call_missed";
}

/// Extracts the set of `@username`-mentioned usernames from a message body,
/// lowercased for case-insensitive matching against stored usernames.
/// Usernames may contain ASCII letters, digits, `_` and `.`
/// (`crates/auth`'s `validate_register`), so a mention is `@` followed by
/// one or more of those characters.
pub fn extract_mentions(body: &str) -> HashSet<String> {
    body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '@'))
        .filter_map(|word| word.strip_prefix('@'))
        .filter(|name| !name.is_empty() && !name.contains('@'))
        .map(str::to_ascii_lowercase)
        .collect()
}

async fn is_enabled(pool: &PgPool, user_id: Id, notification_kind: &str) -> Result<bool, AppError> {
    let Some(prefs) = NotificationRepository::new(pool)
        .get_preferences(user_id)
        .await?
    else {
        return Ok(true);
    };
    Ok(match notification_kind {
        kind::MENTION => prefs.mentions_enabled,
        kind::DIRECT_MESSAGE => prefs.direct_messages_enabled,
        kind::CALL_MISSED => prefs.calls_enabled,
        _ => true,
    })
}

async fn create_if_enabled(
    pool: &PgPool,
    recipient_id: Id,
    notification_kind: &str,
    payload: serde_json::Value,
) -> Result<Option<NotificationDto>, AppError> {
    if !is_enabled(pool, recipient_id, notification_kind).await? {
        return Ok(None);
    }
    let notification = NotificationRepository::new(pool)
        .create(
            namphar_vc_common::new_id(),
            recipient_id,
            notification_kind,
            payload,
        )
        .await?;
    Ok(Some(to_notification_dto(notification)))
}

/// Notifies `recipient_id` that `actor_id` mentioned them in `message_id`.
/// Returns `None` when `recipient_id`'s `mentions_enabled` preference is off.
pub async fn notify_mention(
    pool: &PgPool,
    recipient_id: Id,
    actor_id: Id,
    conversation_id: Id,
    message_id: Id,
) -> Result<Option<NotificationDto>, AppError> {
    create_if_enabled(
        pool,
        recipient_id,
        kind::MENTION,
        json!({
            "actor_id": actor_id,
            "conversation_id": conversation_id,
            "message_id": message_id,
        }),
    )
    .await
}

/// Notifies `recipient_id` of a new direct-conversation message from
/// `actor_id`. Returns `None` when `recipient_id`'s `direct_messages_enabled`
/// preference is off.
pub async fn notify_direct_message(
    pool: &PgPool,
    recipient_id: Id,
    actor_id: Id,
    conversation_id: Id,
    message_id: Id,
) -> Result<Option<NotificationDto>, AppError> {
    create_if_enabled(
        pool,
        recipient_id,
        kind::DIRECT_MESSAGE,
        json!({
            "actor_id": actor_id,
            "conversation_id": conversation_id,
            "message_id": message_id,
        }),
    )
    .await
}

/// Notifies `recipient_id` (the callee) that `actor_id`'s call to them went
/// unanswered. Returns `None` when `recipient_id`'s `calls_enabled`
/// preference is off.
pub async fn notify_missed_call(
    pool: &PgPool,
    recipient_id: Id,
    actor_id: Id,
    call_id: Id,
) -> Result<Option<NotificationDto>, AppError> {
    create_if_enabled(
        pool,
        recipient_id,
        kind::CALL_MISSED,
        json!({ "actor_id": actor_id, "call_id": call_id }),
    )
    .await
}

/// Keyset-paginated, newest-first notification history for the caller
/// (`docs/api/rest-api.md` §Notifications).
pub async fn list_notifications(
    pool: &PgPool,
    user_id: Id,
    limit: Option<u32>,
    before: Option<&str>,
) -> Result<Page<NotificationDto>, AppError> {
    let page_size = clamp_page_size(limit);
    let cursor = match before {
        Some(raw) if !raw.is_empty() => Some(
            Cursor::decode(raw)
                .ok_or_else(|| AppError::Validation("invalid pagination cursor".into()))?,
        ),
        _ => None,
    };

    let fetch_limit = i64::from(page_size) + 1;
    let mut rows = NotificationRepository::new(pool)
        .list_before(user_id, cursor.map(|c| (c.created_at, c.id)), fetch_limit)
        .await?;

    let truncated = rows.len() as u32 > page_size;
    rows.truncate(page_size as usize);
    let next_cursor = if truncated {
        rows.last().map(|n| {
            Cursor {
                created_at: n.created_at,
                id: n.id,
            }
            .encode()
        })
    } else {
        None
    };

    Ok(Page {
        items: rows.into_iter().map(to_notification_dto).collect(),
        next_cursor,
    })
}

pub async fn unread_count(pool: &PgPool, user_id: Id) -> Result<i64, AppError> {
    Ok(NotificationRepository::new(pool)
        .unread_count(user_id)
        .await?)
}

pub async fn mark_read(
    pool: &PgPool,
    user_id: Id,
    notification_id: Id,
) -> Result<NotificationDto, AppError> {
    let notification = NotificationRepository::new(pool)
        .mark_read(user_id, notification_id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(to_notification_dto(notification))
}

pub async fn mark_all_read(pool: &PgPool, user_id: Id) -> Result<u64, AppError> {
    Ok(NotificationRepository::new(pool)
        .mark_all_read(user_id)
        .await?)
}

/// Defaults to all-enabled when no `notification_preferences` row exists —
/// no row is auto-created at registration.
pub async fn get_preferences(
    pool: &PgPool,
    user_id: Id,
) -> Result<NotificationPreferencesDto, AppError> {
    let prefs = NotificationRepository::new(pool)
        .get_preferences(user_id)
        .await?;
    Ok(match prefs {
        Some(p) => to_preferences_dto(p),
        None => NotificationPreferencesDto {
            mentions_enabled: true,
            direct_messages_enabled: true,
            calls_enabled: true,
        },
    })
}

/// Partial update: an omitted field keeps its current (or default) value.
pub async fn update_preferences(
    pool: &PgPool,
    user_id: Id,
    mentions_enabled: Option<bool>,
    direct_messages_enabled: Option<bool>,
    calls_enabled: Option<bool>,
) -> Result<NotificationPreferencesDto, AppError> {
    let current = get_preferences(pool, user_id).await?;
    let prefs = NotificationRepository::new(pool)
        .upsert_preferences(
            user_id,
            mentions_enabled.unwrap_or(current.mentions_enabled),
            direct_messages_enabled.unwrap_or(current.direct_messages_enabled),
            calls_enabled.unwrap_or(current.calls_enabled),
        )
        .await?;
    Ok(to_preferences_dto(prefs))
}

fn to_notification_dto(n: Notification) -> NotificationDto {
    NotificationDto {
        id: n.id,
        kind: n.kind,
        payload: n.payload,
        read_at: n.read_at,
        created_at: n.created_at,
    }
}

fn to_preferences_dto(p: NotificationPreferences) -> NotificationPreferencesDto {
    NotificationPreferencesDto {
        mentions_enabled: p.mentions_enabled,
        direct_messages_enabled: p.direct_messages_enabled,
        calls_enabled: p.calls_enabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_mentions_finds_at_mentions_and_ignores_emails() {
        let mentions = extract_mentions("hey @Alice and @bob.smith, cc contact@example.com");
        assert_eq!(
            mentions,
            HashSet::from(["alice".to_string(), "bob.smith".to_string()])
        );
    }

    #[test]
    fn extract_mentions_ignores_bare_at_sign() {
        assert!(extract_mentions("just an @ sign").is_empty());
    }
}
