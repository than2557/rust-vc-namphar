use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::Server;

pub struct ServerRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> ServerRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    /// Creates a server plus its owner's `server_members` row in a single
    /// transaction (the owner is always the first member).
    pub async fn create(&self, id: Id, name: &str, owner_id: Id) -> Result<Server, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let server = sqlx::query_as!(
            Server,
            r#"
            INSERT INTO servers (id, name, owner_id)
            VALUES ($1, $2, $3)
            RETURNING id, name, owner_id, icon_url, created_at, updated_at
            "#,
            id,
            name,
            owner_id,
        )
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query!(
            r#"INSERT INTO server_members (server_id, user_id) VALUES ($1, $2)"#,
            id,
            owner_id,
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(server)
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<Server>, sqlx::Error> {
        sqlx::query_as!(
            Server,
            r#"SELECT id, name, owner_id, icon_url, created_at, updated_at FROM servers WHERE id = $1"#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    pub async fn is_member(&self, server_id: Id, user_id: Id) -> Result<bool, sqlx::Error> {
        let row = sqlx::query!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM server_members WHERE server_id = $1 AND user_id = $2
            ) AS "is_member!"
            "#,
            server_id,
            user_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.is_member)
    }

    /// Idempotent: joining a server you're already a member of is a no-op.
    pub async fn add_member(&self, server_id: Id, user_id: Id) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"
            INSERT INTO server_members (server_id, user_id)
            VALUES ($1, $2)
            ON CONFLICT (server_id, user_id) DO NOTHING
            "#,
            server_id,
            user_id,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Every server `user_id` belongs to, oldest first — backs `GET /servers`
    /// (the UI's server list), since Phase 4 has no discovery/invite system
    /// for finding servers you're not already a member of.
    pub async fn list_for_user(&self, user_id: Id) -> Result<Vec<Server>, sqlx::Error> {
        sqlx::query_as!(
            Server,
            r#"
            SELECT s.id, s.name, s.owner_id, s.icon_url, s.created_at, s.updated_at
            FROM servers s
            INNER JOIN server_members m ON m.server_id = s.id AND m.user_id = $1
            ORDER BY s.created_at ASC
            "#,
            user_id,
        )
        .fetch_all(self.pool)
        .await
    }

    pub async fn member_ids(&self, server_id: Id) -> Result<Vec<Id>, sqlx::Error> {
        let rows = sqlx::query!(
            r#"SELECT user_id FROM server_members WHERE server_id = $1"#,
            server_id,
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.user_id).collect())
    }

    /// Hard-deletes the server; `ON DELETE CASCADE` takes its membership,
    /// channels, channel members and conversations with it.
    pub async fn delete(&self, id: Id) -> Result<bool, sqlx::Error> {
        let result = sqlx::query!(r#"DELETE FROM servers WHERE id = $1"#, id)
            .execute(self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }
}
