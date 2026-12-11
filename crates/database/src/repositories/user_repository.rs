use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::User;

pub struct UserRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> UserRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    pub async fn create(
        &self,
        id: Id,
        username: &str,
        email: &str,
        password_hash: &str,
        display_name: &str,
    ) -> Result<User, sqlx::Error> {
        sqlx::query_as!(
            User,
            r#"
            INSERT INTO users (id, username, email, password_hash, display_name)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, username, email, password_hash, display_name, is_active,
                      created_at, updated_at, deleted_at
            "#,
            id,
            username,
            email,
            password_hash,
            display_name,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Looks up an active (not soft-deleted) user by username or email,
    /// case-insensitively. Used for both login and registration uniqueness
    /// checks; the authoritative uniqueness guarantee is still the database's
    /// partial unique indexes (`uq_users_username`, `uq_users_email`), so
    /// this read is a best-effort pre-check, not a race-free guard on its own.
    pub async fn find_by_username_or_email(
        &self,
        value: &str,
    ) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as!(
            User,
            r#"
            SELECT id, username, email, password_hash, display_name, is_active,
                   created_at, updated_at, deleted_at
            FROM users
            WHERE deleted_at IS NULL
              AND (lower(username) = lower($1) OR lower(email) = lower($1))
            "#,
            value,
        )
        .fetch_optional(self.pool)
        .await
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as!(
            User,
            r#"
            SELECT id, username, email, password_hash, display_name, is_active,
                   created_at, updated_at, deleted_at
            FROM users
            WHERE id = $1 AND deleted_at IS NULL
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// `None` when `id` doesn't exist or is soft-deleted (`PATCH /users/me`
    /// treats this as `404`, same as a vanished-mid-request row would be).
    pub async fn update_display_name(
        &self,
        id: Id,
        display_name: &str,
    ) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as!(
            User,
            r#"
            UPDATE users SET display_name = $2, updated_at = now()
            WHERE id = $1 AND deleted_at IS NULL
            RETURNING id, username, email, password_hash, display_name, is_active,
                      created_at, updated_at, deleted_at
            "#,
            id,
            display_name,
        )
        .fetch_optional(self.pool)
        .await
    }
}
