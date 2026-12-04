use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::{VoiceChannel, VoiceChannelMember};

pub struct VoiceChannelRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> VoiceChannelRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    pub async fn create(
        &self,
        id: Id,
        server_id: Id,
        name: &str,
        sfu_room_name: &str,
        created_by: Id,
    ) -> Result<VoiceChannel, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannel,
            r#"
            INSERT INTO voice_channels (id, server_id, name, sfu_room_name, created_by)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, server_id, name, sfu_room_name, max_participants, created_by, created_at, closed_at
            "#,
            id,
            server_id,
            name,
            sfu_room_name,
            created_by,
        )
        .fetch_one(self.pool)
        .await
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<VoiceChannel>, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannel,
            r#"
            SELECT id, server_id, name, sfu_room_name, max_participants, created_by, created_at, closed_at
            FROM voice_channels WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Every channel still listed for a server, oldest first — a channel at
    /// zero members is still returned (persistent-channel semantics, see
    /// `docs/database/erd.md` §3).
    pub async fn list_for_server(&self, server_id: Id) -> Result<Vec<VoiceChannel>, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannel,
            r#"
            SELECT id, server_id, name, sfu_room_name, max_participants, created_by, created_at, closed_at
            FROM voice_channels
            WHERE server_id = $1 AND closed_at IS NULL
            ORDER BY created_at ASC
            "#,
            server_id,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Marks a channel deleted (owner-only, per `docs/api/rest-api.md`).
    /// Returns `None` if it was already closed.
    pub async fn close(&self, id: Id) -> Result<Option<VoiceChannel>, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannel,
            r#"
            UPDATE voice_channels SET closed_at = now()
            WHERE id = $1 AND closed_at IS NULL
            RETURNING id, server_id, name, sfu_room_name, max_participants, created_by, created_at, closed_at
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    pub async fn member_count(&self, channel_id: Id) -> Result<i64, sqlx::Error> {
        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM voice_channel_members WHERE channel_id = $1"#,
            channel_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.count)
    }

    pub async fn is_member(&self, channel_id: Id, user_id: Id) -> Result<bool, sqlx::Error> {
        let row = sqlx::query!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM voice_channel_members WHERE channel_id = $1 AND user_id = $2
            ) AS "is_member!"
            "#,
            channel_id,
            user_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.is_member)
    }

    /// Idempotent: re-joining a channel you're already in is a no-op (keeps
    /// the original `joined_at`) but still returns the existing row, via the
    /// `DO UPDATE ... RETURNING` idiom (the update itself is a no-op).
    pub async fn add_member(
        &self,
        channel_id: Id,
        user_id: Id,
    ) -> Result<VoiceChannelMember, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannelMember,
            r#"
            INSERT INTO voice_channel_members (channel_id, user_id)
            VALUES ($1, $2)
            ON CONFLICT (channel_id, user_id) DO UPDATE SET channel_id = EXCLUDED.channel_id
            RETURNING channel_id, user_id, is_muted, is_speaking, joined_at
            "#,
            channel_id,
            user_id,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Leaving deletes the row outright (`docs/database/erd.md` §3: no
    /// retention requirement for per-join membership) — the channel itself is
    /// untouched.
    pub async fn remove_member(&self, channel_id: Id, user_id: Id) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"DELETE FROM voice_channel_members WHERE channel_id = $1 AND user_id = $2"#,
            channel_id,
            user_id,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn members(&self, channel_id: Id) -> Result<Vec<VoiceChannelMember>, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannelMember,
            r#"
            SELECT channel_id, user_id, is_muted, is_speaking, joined_at
            FROM voice_channel_members WHERE channel_id = $1
            "#,
            channel_id,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Every member row across every (open) channel of a server in one
    /// query, for building the `GET /servers/{id}` channel list without
    /// per-channel round-trips.
    pub async fn members_for_server(
        &self,
        server_id: Id,
    ) -> Result<Vec<VoiceChannelMember>, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannelMember,
            r#"
            SELECT m.channel_id, m.user_id, m.is_muted, m.is_speaking, m.joined_at
            FROM voice_channel_members m
            INNER JOIN voice_channels c ON c.id = m.channel_id
            WHERE c.server_id = $1 AND c.closed_at IS NULL
            "#,
            server_id,
        )
        .fetch_all(self.pool)
        .await
    }

    /// Partial update of a member's mute/speaking state (client-reported,
    /// per `docs/api/websocket-events.md` §4.6 — `None` leaves a field
    /// unchanged). Returns `None` if the user isn't currently a member.
    pub async fn update_member_state(
        &self,
        channel_id: Id,
        user_id: Id,
        is_muted: Option<bool>,
        is_speaking: Option<bool>,
    ) -> Result<Option<VoiceChannelMember>, sqlx::Error> {
        sqlx::query_as!(
            VoiceChannelMember,
            r#"
            UPDATE voice_channel_members
            SET is_muted = COALESCE($3, is_muted),
                is_speaking = COALESCE($4, is_speaking)
            WHERE channel_id = $1 AND user_id = $2
            RETURNING channel_id, user_id, is_muted, is_speaking, joined_at
            "#,
            channel_id,
            user_id,
            is_muted,
            is_speaking,
        )
        .fetch_optional(self.pool)
        .await
    }
}
