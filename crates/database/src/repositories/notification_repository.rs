use namphar_vc_common::Id;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::models::{Notification, NotificationPreferences};

pub struct NotificationRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> NotificationRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    pub async fn create(
        &self,
        id: Id,
        user_id: Id,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<Notification, sqlx::Error> {
        sqlx::query_as!(
            Notification,
            r#"
            INSERT INTO notifications (id, user_id, kind, payload)
            VALUES ($1, $2, $3, $4)
            RETURNING id, user_id, kind, payload, read_at, created_at
            "#,
            id,
            user_id,
            kind,
            payload,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Keyset-paginated, newest-first — mirrors
    /// `MessageRepository::list_before`.
    pub async fn list_before(
        &self,
        user_id: Id,
        cursor: Option<(OffsetDateTime, Id)>,
        limit: i64,
    ) -> Result<Vec<Notification>, sqlx::Error> {
        match cursor {
            Some((created_at, id)) => {
                sqlx::query_as!(
                    Notification,
                    r#"
                    SELECT id, user_id, kind, payload, read_at, created_at
                    FROM notifications
                    WHERE user_id = $1 AND (created_at, id) < ($2, $3)
                    ORDER BY created_at DESC, id DESC
                    LIMIT $4
                    "#,
                    user_id,
                    created_at,
                    id,
                    limit,
                )
                .fetch_all(self.pool)
                .await
            }
            None => {
                sqlx::query_as!(
                    Notification,
                    r#"
                    SELECT id, user_id, kind, payload, read_at, created_at
                    FROM notifications
                    WHERE user_id = $1
                    ORDER BY created_at DESC, id DESC
                    LIMIT $2
                    "#,
                    user_id,
                    limit,
                )
                .fetch_all(self.pool)
                .await
            }
        }
    }

    /// Backed by `idx_notifications_user_unread`.
    pub async fn unread_count(&self, user_id: Id) -> Result<i64, sqlx::Error> {
        let row = sqlx::query!(
            r#"
            SELECT COUNT(*) AS "count!" FROM notifications
            WHERE user_id = $1 AND read_at IS NULL
            "#,
            user_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.count)
    }

    /// `None` when the notification doesn't exist, isn't the caller's, or
    /// was already read (idempotent-safe no-op, not an error).
    pub async fn mark_read(
        &self,
        user_id: Id,
        notification_id: Id,
    ) -> Result<Option<Notification>, sqlx::Error> {
        sqlx::query_as!(
            Notification,
            r#"
            UPDATE notifications SET read_at = now()
            WHERE id = $1 AND user_id = $2 AND read_at IS NULL
            RETURNING id, user_id, kind, payload, read_at, created_at
            "#,
            notification_id,
            user_id,
        )
        .fetch_optional(self.pool)
        .await
    }

    pub async fn mark_all_read(&self, user_id: Id) -> Result<u64, sqlx::Error> {
        let result = sqlx::query!(
            r#"UPDATE notifications SET read_at = now() WHERE user_id = $1 AND read_at IS NULL"#,
            user_id,
        )
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn get_preferences(
        &self,
        user_id: Id,
    ) -> Result<Option<NotificationPreferences>, sqlx::Error> {
        sqlx::query_as!(
            NotificationPreferences,
            r#"
            SELECT user_id, mentions_enabled, direct_messages_enabled, calls_enabled, updated_at
            FROM notification_preferences WHERE user_id = $1
            "#,
            user_id,
        )
        .fetch_optional(self.pool)
        .await
    }

    pub async fn upsert_preferences(
        &self,
        user_id: Id,
        mentions_enabled: bool,
        direct_messages_enabled: bool,
        calls_enabled: bool,
    ) -> Result<NotificationPreferences, sqlx::Error> {
        sqlx::query_as!(
            NotificationPreferences,
            r#"
            INSERT INTO notification_preferences
                (user_id, mentions_enabled, direct_messages_enabled, calls_enabled)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (user_id) DO UPDATE SET
                mentions_enabled = EXCLUDED.mentions_enabled,
                direct_messages_enabled = EXCLUDED.direct_messages_enabled,
                calls_enabled = EXCLUDED.calls_enabled,
                updated_at = now()
            RETURNING user_id, mentions_enabled, direct_messages_enabled, calls_enabled, updated_at
            "#,
            user_id,
            mentions_enabled,
            direct_messages_enabled,
            calls_enabled,
        )
        .fetch_one(self.pool)
        .await
    }
}
