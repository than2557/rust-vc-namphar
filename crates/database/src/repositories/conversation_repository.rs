use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::{Conversation, ConversationMembership, ConversationSummary};

pub struct ConversationRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> ConversationRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    /// Returns the existing direct conversation between exactly these two
    /// users, if one exists (deduplication per `docs/database/erd.md` §2).
    pub async fn find_direct_between(
        &self,
        user_a: Id,
        user_b: Id,
    ) -> Result<Option<Conversation>, sqlx::Error> {
        sqlx::query_as!(
            Conversation,
            r#"
            SELECT c.id, c.kind, c.name, c.topic, c.owner_id, c.server_id,
                   c.created_at, c.updated_at, c.deleted_at
            FROM conversations c
            WHERE c.kind = 'direct'
              AND c.deleted_at IS NULL
              AND EXISTS (
                  SELECT 1 FROM conversation_members m1
                  WHERE m1.conversation_id = c.id AND m1.user_id = $1
              )
              AND EXISTS (
                  SELECT 1 FROM conversation_members m2
                  WHERE m2.conversation_id = c.id AND m2.user_id = $2
              )
              AND (SELECT COUNT(*) FROM conversation_members m WHERE m.conversation_id = c.id) = 2
            "#,
            user_a,
            user_b,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Creates a new direct conversation between two users in a single
    /// transaction (conversation row + both membership rows).
    pub async fn create_direct(
        &self,
        id: Id,
        owner_id: Id,
        member_ids: [Id; 2],
    ) -> Result<Conversation, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let conversation = sqlx::query_as!(
            Conversation,
            r#"
            INSERT INTO conversations (id, kind, owner_id)
            VALUES ($1, 'direct', $2)
            RETURNING id, kind, name, topic, owner_id, server_id, created_at, updated_at, deleted_at
            "#,
            id,
            owner_id,
        )
        .fetch_one(&mut *tx)
        .await?;

        for member_id in member_ids {
            sqlx::query!(
                r#"
                INSERT INTO conversation_members (conversation_id, user_id, role)
                VALUES ($1, $2, 'member')
                "#,
                id,
                member_id,
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(conversation)
    }

    /// Creates a new group conversation owned by `owner_id`, with `owner_id`
    /// given the `'owner'` role and every id in `member_ids` (deduplicated
    /// against `owner_id`) given `'member'`, in a single transaction.
    pub async fn create_group(
        &self,
        id: Id,
        owner_id: Id,
        name: &str,
        server_id: Option<Id>,
        member_ids: &[Id],
    ) -> Result<Conversation, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let conversation = sqlx::query_as!(
            Conversation,
            r#"
            INSERT INTO conversations (id, kind, name, owner_id, server_id)
            VALUES ($1, 'group', $2, $3, $4)
            RETURNING id, kind, name, topic, owner_id, server_id, created_at, updated_at, deleted_at
            "#,
            id,
            name,
            owner_id,
            server_id,
        )
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query!(
            r#"
            INSERT INTO conversation_members (conversation_id, user_id, role)
            VALUES ($1, $2, 'owner')
            "#,
            id,
            owner_id,
        )
        .execute(&mut *tx)
        .await?;

        for member_id in member_ids.iter().filter(|m| **m != owner_id) {
            sqlx::query!(
                r#"
                INSERT INTO conversation_members (conversation_id, user_id, role)
                VALUES ($1, $2, 'member')
                "#,
                id,
                member_id,
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(conversation)
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<Conversation>, sqlx::Error> {
        sqlx::query_as!(
            Conversation,
            r#"
            SELECT id, kind, name, topic, owner_id, server_id, created_at, updated_at, deleted_at
            FROM conversations
            WHERE id = $1 AND deleted_at IS NULL
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    pub async fn is_member(&self, conversation_id: Id, user_id: Id) -> Result<bool, sqlx::Error> {
        let row = sqlx::query!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM conversation_members
                WHERE conversation_id = $1 AND user_id = $2
            ) AS "is_member!"
            "#,
            conversation_id,
            user_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.is_member)
    }

    pub async fn member_ids(&self, conversation_id: Id) -> Result<Vec<Id>, sqlx::Error> {
        let rows = sqlx::query!(
            r#"SELECT user_id FROM conversation_members WHERE conversation_id = $1"#,
            conversation_id,
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.user_id).collect())
    }

    pub async fn member_count(&self, conversation_id: Id) -> Result<i64, sqlx::Error> {
        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM conversation_members WHERE conversation_id = $1"#,
            conversation_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.count)
    }

    /// `None` when `user_id` is not a member at all — distinct from any
    /// actual role value, so callers can tell "not a member" from "a member
    /// with the lowest role" without a separate `is_member` round trip.
    pub async fn member_role(
        &self,
        conversation_id: Id,
        user_id: Id,
    ) -> Result<Option<String>, sqlx::Error> {
        let row = sqlx::query!(
            r#"
            SELECT role FROM conversation_members
            WHERE conversation_id = $1 AND user_id = $2
            "#,
            conversation_id,
            user_id,
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|r| r.role))
    }

    /// Lists every member of `conversation_id`, earliest-joined first.
    pub async fn list_members(
        &self,
        conversation_id: Id,
    ) -> Result<Vec<ConversationMembership>, sqlx::Error> {
        sqlx::query_as!(
            ConversationMembership,
            r#"
            SELECT u.id AS user_id, u.username, cm.role, cm.joined_at
            FROM conversation_members cm
            INNER JOIN users u ON u.id = cm.user_id
            WHERE cm.conversation_id = $1
            ORDER BY cm.joined_at ASC
            "#,
            conversation_id,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Idempotent: a no-op (not an error) when `user_id` is already a
    /// member, since the caller is expressing the end state "this user is in
    /// the conversation", same tolerance as Phase 4's channel-join path.
    pub async fn add_member(&self, conversation_id: Id, user_id: Id) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"
            INSERT INTO conversation_members (conversation_id, user_id, role)
            VALUES ($1, $2, 'member')
            ON CONFLICT (conversation_id, user_id) DO NOTHING
            "#,
            conversation_id,
            user_id,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn remove_member(&self, conversation_id: Id, user_id: Id) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"
            DELETE FROM conversation_members
            WHERE conversation_id = $1 AND user_id = $2
            "#,
            conversation_id,
            user_id,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Lists every conversation `user_id` belongs to, most-recently-active
    /// first, with the caller's unread count and (for direct conversations)
    /// the other member's identity — see `docs/api/rest-api.md` §Conversations.
    pub async fn list_for_user(
        &self,
        user_id: Id,
    ) -> Result<Vec<ConversationSummary>, sqlx::Error> {
        sqlx::query_as!(
            ConversationSummary,
            r#"
            SELECT
                c.id AS "id!",
                c.kind AS "kind!",
                c.name,
                c.server_id,
                c.created_at AS "created_at!",
                lm.last_message_at,
                COALESCE(uc.unread_count, 0) AS "unread_count!",
                COALESCE(mc.member_count, 0) AS "member_count!",
                ou.id AS "other_user_id?",
                ou.username AS "other_username?",
                ou.display_name AS "other_display_name?"
            FROM conversations c
            INNER JOIN conversation_members cm
                ON cm.conversation_id = c.id AND cm.user_id = $1
            LEFT JOIN LATERAL (
                SELECT MAX(m.created_at) AS last_message_at
                FROM messages m
                WHERE m.conversation_id = c.id AND m.deleted_at IS NULL
            ) lm ON true
            LEFT JOIN LATERAL (
                SELECT COUNT(*) AS member_count
                FROM conversation_members m
                WHERE m.conversation_id = c.id
            ) mc ON true
            LEFT JOIN LATERAL (
                SELECT COUNT(*) AS unread_count
                FROM messages m
                WHERE m.conversation_id = c.id
                  AND m.deleted_at IS NULL
                  AND m.sender_id IS DISTINCT FROM $1
                  AND NOT EXISTS (
                      SELECT 1 FROM message_receipts r
                      WHERE r.message_id = m.id AND r.user_id = $1 AND r.status = 'read'
                  )
            ) uc ON true
            LEFT JOIN conversation_members om
                ON om.conversation_id = c.id AND om.user_id != $1 AND c.kind = 'direct'
            LEFT JOIN users ou ON ou.id = om.user_id
            WHERE c.deleted_at IS NULL
            ORDER BY COALESCE(lm.last_message_at, c.created_at) DESC
            "#,
            user_id,
        )
        .fetch_all(self.pool)
        .await
    }
}
