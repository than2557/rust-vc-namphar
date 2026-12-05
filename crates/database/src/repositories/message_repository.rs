use namphar_vc_common::Id;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::models::{Message, MessageAttachment, MessageReactionSummary};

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

    /// Adds a reaction (idempotent — a user reacting with the same emoji
    /// twice is a no-op, enforced by the `UNIQUE (message_id, user_id,
    /// emoji)` constraint) and returns the emoji's new total count.
    pub async fn add_reaction(
        &self,
        message_id: Id,
        user_id: Id,
        emoji: &str,
    ) -> Result<i64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        sqlx::query!(
            r#"
            INSERT INTO message_reactions (message_id, user_id, emoji)
            VALUES ($1, $2, $3)
            ON CONFLICT (message_id, user_id, emoji) DO NOTHING
            "#,
            message_id,
            user_id,
            emoji,
        )
        .execute(&mut *tx)
        .await?;

        let count = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM message_reactions WHERE message_id = $1 AND emoji = $2"#,
            message_id,
            emoji,
        )
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(count)
    }

    /// Removes a user's own reaction (a no-op if it wasn't there) and
    /// returns the emoji's new total count.
    pub async fn remove_reaction(
        &self,
        message_id: Id,
        user_id: Id,
        emoji: &str,
    ) -> Result<i64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        sqlx::query!(
            r#"
            DELETE FROM message_reactions
            WHERE message_id = $1 AND user_id = $2 AND emoji = $3
            "#,
            message_id,
            user_id,
            emoji,
        )
        .execute(&mut *tx)
        .await?;

        let count = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM message_reactions WHERE message_id = $1 AND emoji = $2"#,
            message_id,
            emoji,
        )
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(count)
    }

    /// Reaction counts for a batch of messages (one history page), grouped
    /// by emoji, with `me` computed per `viewer_id` — batched in one query
    /// rather than N+1 per message in the page.
    pub async fn reactions_for_messages(
        &self,
        message_ids: &[Id],
        viewer_id: Id,
    ) -> Result<Vec<MessageReactionSummary>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }

        sqlx::query_as!(
            MessageReactionSummary,
            r#"
            SELECT message_id,
                   emoji,
                   COUNT(*) AS "count!",
                   bool_or(user_id = $2) AS "me!"
            FROM message_reactions
            WHERE message_id = ANY($1)
            GROUP BY message_id, emoji
            "#,
            message_ids,
            viewer_id,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Current number of attachments on a message — checked against
    /// `namphar_vc_messaging::MAX_ATTACHMENTS_PER_MESSAGE` before inserting
    /// another one.
    pub async fn attachment_count(&self, message_id: Id) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM message_attachments WHERE message_id = $1"#,
            message_id,
        )
        .fetch_one(self.pool)
        .await
    }

    pub async fn add_attachment(
        &self,
        id: Id,
        message_id: Id,
        file_name: &str,
        content_type: &str,
        size_bytes: i64,
        storage_path: &str,
    ) -> Result<MessageAttachment, sqlx::Error> {
        sqlx::query_as!(
            MessageAttachment,
            r#"
            INSERT INTO message_attachments (id, message_id, file_name, content_type, size_bytes, storage_path)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, message_id, file_name, content_type, size_bytes, storage_path, created_at
            "#,
            id,
            message_id,
            file_name,
            content_type,
            size_bytes,
            storage_path,
        )
        .fetch_one(self.pool)
        .await
    }

    pub async fn find_attachment(&self, id: Id) -> Result<Option<MessageAttachment>, sqlx::Error> {
        sqlx::query_as!(
            MessageAttachment,
            r#"
            SELECT id, message_id, file_name, content_type, size_bytes, storage_path, created_at
            FROM message_attachments
            WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Full-text search of message bodies, scoped to conversations `user_id`
    /// is a member of — the same authorization boundary as history fetches
    /// (`docs/roadmap.md` Phase 5). Ranked by relevance (`ts_rank`), newest
    /// first as a tiebreaker. Soft-deleted messages never match: their
    /// `content` is already cleared by `soft_delete`, so there's nothing
    /// left to search, but the explicit `deleted_at IS NULL` here keeps that
    /// invariant from being load-bearing and self-documents the intent.
    ///
    /// The `to_tsvector('english', m.content)` expression here must match
    /// `idx_messages_content_fts`'s definition exactly for Postgres to use
    /// the index rather than a sequential scan.
    pub async fn search(
        &self,
        user_id: Id,
        query: &str,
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
            WHERE m.deleted_at IS NULL
              AND to_tsvector('english', m.content) @@ plainto_tsquery('english', $2)
            ORDER BY ts_rank(to_tsvector('english', m.content), plainto_tsquery('english', $2)) DESC,
                     m.created_at DESC
            LIMIT $3
            "#,
            user_id,
            query,
            limit,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Attachments for a batch of messages (one history page), same
    /// batching rationale as `reactions_for_messages`.
    pub async fn attachments_for_messages(
        &self,
        message_ids: &[Id],
    ) -> Result<Vec<MessageAttachment>, sqlx::Error> {
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }

        sqlx::query_as!(
            MessageAttachment,
            r#"
            SELECT id, message_id, file_name, content_type, size_bytes, storage_path, created_at
            FROM message_attachments
            WHERE message_id = ANY($1)
            ORDER BY created_at ASC
            "#,
            message_ids,
        )
        .fetch_all(self.pool)
        .await
    }
}
