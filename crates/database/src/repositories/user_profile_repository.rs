use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::UserProfile;

pub struct UserProfileRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> UserProfileRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, user_id: Id) -> Result<Option<UserProfile>, sqlx::Error> {
        sqlx::query_as!(
            UserProfile,
            r#"
            SELECT user_id, avatar_url, banner_url, bio, created_at, updated_at
            FROM user_profiles WHERE user_id = $1
            "#,
            user_id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Partial update: only `bio` changes; `avatar_url`/`banner_url` are left
    /// untouched on an existing row, or default to `NULL` when this is the
    /// row's first insert. `bio = None` clears it.
    pub async fn upsert_bio(
        &self,
        user_id: Id,
        bio: Option<&str>,
    ) -> Result<UserProfile, sqlx::Error> {
        sqlx::query_as!(
            UserProfile,
            r#"
            INSERT INTO user_profiles (user_id, bio)
            VALUES ($1, $2)
            ON CONFLICT (user_id) DO UPDATE SET bio = EXCLUDED.bio, updated_at = now()
            RETURNING user_id, avatar_url, banner_url, bio, created_at, updated_at
            "#,
            user_id,
            bio,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Partial update: only `avatar_url` changes — same shape as
    /// `upsert_bio`.
    pub async fn upsert_avatar_url(
        &self,
        user_id: Id,
        avatar_url: &str,
    ) -> Result<UserProfile, sqlx::Error> {
        sqlx::query_as!(
            UserProfile,
            r#"
            INSERT INTO user_profiles (user_id, avatar_url)
            VALUES ($1, $2)
            ON CONFLICT (user_id) DO UPDATE SET avatar_url = EXCLUDED.avatar_url, updated_at = now()
            RETURNING user_id, avatar_url, banner_url, bio, created_at, updated_at
            "#,
            user_id,
            avatar_url,
        )
        .fetch_one(self.pool)
        .await
    }
}
