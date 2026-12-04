use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::Device;

pub struct DeviceRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> DeviceRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    /// Finds an existing device for this user by name+platform (one logical
    /// device re-authenticating), or creates a new one. Also bumps
    /// `last_seen_at` on every call, since it is invoked once per login.
    pub async fn find_or_create(
        &self,
        id: Id,
        user_id: Id,
        name: &str,
        platform: &str,
    ) -> Result<Device, sqlx::Error> {
        if let Some(existing) = sqlx::query_as!(
            Device,
            r#"
            UPDATE devices
            SET last_seen_at = now(), updated_at = now()
            WHERE user_id = $1 AND name = $2 AND platform = $3
            RETURNING id, user_id, name, platform, push_token, last_seen_at, created_at, updated_at
            "#,
            user_id,
            name,
            platform,
        )
        .fetch_optional(self.pool)
        .await?
        {
            return Ok(existing);
        }

        sqlx::query_as!(
            Device,
            r#"
            INSERT INTO devices (id, user_id, name, platform, last_seen_at)
            VALUES ($1, $2, $3, $4, now())
            RETURNING id, user_id, name, platform, push_token, last_seen_at, created_at, updated_at
            "#,
            id,
            user_id,
            name,
            platform,
        )
        .fetch_one(self.pool)
        .await
    }
}
