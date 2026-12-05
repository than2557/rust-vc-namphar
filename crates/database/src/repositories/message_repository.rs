use namphar_vc_common::Id;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::models::Message;

pub struct MessageRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> MessageRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    /// Inserts a message and bumps the parent conversation's `updated_at` in
    /// one transaction, so `ConversationRepository::list_for_user`'s
    /// most-recently-active ordering stays correct even if `last_message_at`
    /// were ever derived from `conversations.updated_at` instead.
    pub async fn create(
        &self,
        id: Id,
        conversation_id: Id,
        sender_id: Id,
        content: &str,
    ) -> Result<Message, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let message = sqlx::query_as!(
            Message,
            r#"
            INSERT INTO messages (id, conversation_id, sender_id, message_type, content)
            VALUES ($1, $2, $3, 'text', $4)
            RETURNING id, conversation_id, sender_id, reply_to_message_id, message_type,
                      content, edited_at, deleted_at, created_at
            "#,
            id,
            conversation_id,
            sender_id,
            content,
        )
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query!(
            r#"UPDATE conversations SET updated_at = now() WHERE id = $1"#,
            conversation_id,
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(message)
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<Message>, sqlx::Error> {
        sqlx::query_as!(
            Message,
            r#"
            SELECT id, conversation_id, sender_id, reply_to_message_id, message_type,
                   content, edited_at, deleted_at, created_at
            FROM messages
            WHERE id = $1 AND deleted_at IS NULL
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Edits a not-yet-deleted message's content and sets `edited_at`.
    pub async fn update_content(&self, id: Id, content: &str) -> Result<Message, sqlx::Error> {
        sqlx::query_as!(
            Message,
            r#"
            UPDATE messages
            SET content = $2, edited_at = now()
            WHERE id = $1 AND deleted_at IS NULL
            RETURNING id, conversation_id, sender_id, reply_to_message_id, message_type,
                      content, edited_at, deleted_at, created_at
            "#,
            id,
            content,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Soft-deletes a message: sets `deleted_at` and clears `content`, so the
    /// body is actually gone from the database rather than merely hidden —
    /// the row (and thus the tombstone) stays for history (`docs/database/erd.md` §7).
    pub async fn soft_delete(&self, id: Id) -> Result<Message, sqlx::Error> {
        sqlx::query_as!(
            Message,
            r#"
            UPDATE messages
            SET deleted_at = now(), content = NULL
            WHERE id = $1 AND deleted_at IS NULL
            RETURNING id, conversation_id, sender_id, reply_to_message_id, message_type,
                      content, edited_at, deleted_at, created_at
            "#,
            id,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Keyset-paginated history, newest first. `before` is `None` for the
    /// most recent page; otherwise only messages strictly older than the
    /// given `(created_at, id)` cursor are returned (see
    /// `namphar_vc_common::pagination`). Includes soft-deleted messages —
    /// deleted messages render as a tombstone for participants who'd already
    /// seen them (`docs/database/erd.md` §7), not a hard gap in history.
    pub async fn list_before(
        &self,
        conversation_id: Id,
        before: Option<(OffsetDateTime, Id)>,
        limit: i64,
    ) -> Result<Vec<Message>, sqlx::Error> {
        match before {
            Some((created_at, id)) => {
                sqlx::query_as!(
                    Message,
                    r#"
                    SELECT id, conversation_id, sender_id, reply_to_message_id, message_type,
                           content, edited_at, deleted_at, created_at
                    FROM messages
                    WHERE conversation_id = $1
                      AND (created_at, id) < ($2, $3)
                    ORDER BY created_at DESC, id DESC
                    LIMIT $4
                    "#,
                    conversation_id,
                    created_at,
                    id,
                    limit,
                )
                .fetch_all(self.pool)
                .await
            }
            None => {
                sqlx::query_as!(
                    Message,
                    r#"
                    SELECT id, conversation_id, sender_id, reply_to_message_id, message_type,
                           content, edited_at, deleted_at, created_at
                    FROM messages
                    WHERE conversation_id = $1
                    ORDER BY created_at DESC, id DESC
                    LIMIT $2
                    "#,
                    conversation_id,
                    limit,
                )
                .fetch_all(self.pool)
                .await
            }
        }
    }

    /// All messages after `since`, across every conversation `user_id`
    /// belongs to, oldest first — the reconnect/offline-sync catch-up query
    /// (`docs/api/websocket-events.md` §7). Capped at `limit + 1` so the
    /// caller can tell whether the result was truncated without a second
    /// COUNT query. Includes soft-deleted messages, same as `list_before`,
    /// so a client that reconnects sees the same tombstones a client that
    /// stayed connected would have gotten via `message.deleted`.
    pub async fn list_since_for_user(
        &self,
        user_id: Id,
        since: OffsetDateTime,
        limit: i64,
    ) -> Result<Vec<Message>, sqlx::Error> {
        sqlx::query_as!(
            Message,
            r#"
            SELECT m.id, m.conversation_id, m.sender_id, m.reply_to_message_id,
                   m.message_type, m.content, m.edited_at, m.deleted_at, m.created_at
            FROM messages m
            INNER JOIN conversation_members cm
                ON cm.conversation_id = m.conversation_id AND cm.user_id = $1
            WHERE m.created_at > $2
            ORDER BY m.created_at ASC, m.id ASC
            LIMIT $3
            "#,
            user_id,
            since,
            limit,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Records (or upgrades) a delivery/read receipt. A receipt already at
    /// `'read'` is never downgraded back to `'delivered'` by a stale/retried
    /// `message.delivered` frame.
    pub async fn upsert_receipt(
        &self,
        message_id: Id,
        user_id: Id,
        status: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"
            INSERT INTO message_receipts (message_id, user_id, status)
            VALUES ($1, $2, $3)
            ON CONFLICT (message_id, user_id) DO UPDATE
            SET status = CASE
                    WHEN message_receipts.status = 'read' THEN 'read'
                    ELSE EXCLUDED.status
                END,
                updated_at = now()
            "#,
            message_id,
            user_id,
            status,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}
