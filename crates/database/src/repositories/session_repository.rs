use namphar_vc_common::Id;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::models::UserSession;

pub struct SessionRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> SessionRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create(
        &self,
        id: Id,
        user_id: Id,
        device_id: Option<Id>,
        refresh_token_hash: &str,
        access_token_id: Id,
        user_agent: Option<&str>,
        ip_address: Option<&str>,
        expires_at: OffsetDateTime,
    ) -> Result<UserSession, sqlx::Error> {
        sqlx::query_as!(
            UserSession,
            r#"
            INSERT INTO user_sessions
                (id, user_id, device_id, refresh_token_hash, current_access_token_id,
                 user_agent, ip_address, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id, user_id, device_id, refresh_token_hash, previous_refresh_token_hash,
                      current_access_token_id, user_agent, ip_address, expires_at, revoked_at,
                      created_at, updated_at
            "#,
            id,
            user_id,
            device_id,
            refresh_token_hash,
            access_token_id,
            user_agent,
            ip_address,
            expires_at,
        )
        .fetch_one(self.pool)
        .await
    }

    /// Looks up a session by its *current* refresh token hash, only if it is
    /// not revoked and has not expired. Used on `/auth/refresh`.
    pub async fn find_active_by_refresh_hash(
        &self,
        refresh_token_hash: &str,
    ) -> Result<Option<UserSession>, sqlx::Error> {
        sqlx::query_as!(
            UserSession,
            r#"
            SELECT id, user_id, device_id, refresh_token_hash, previous_refresh_token_hash,
                   current_access_token_id, user_agent, ip_address, expires_at, revoked_at,
                   created_at, updated_at
            FROM user_sessions
            WHERE refresh_token_hash = $1 AND revoked_at IS NULL AND expires_at > now()
            "#,
            refresh_token_hash,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Looks up a session whose refresh token was rotated away from this
    /// exact hash — a hit means `refresh_token_hash` is a *replayed* token,
    /// regardless of whether the session is currently revoked or expired.
    pub async fn find_by_previous_hash(
        &self,
        previous_refresh_token_hash: &str,
    ) -> Result<Option<UserSession>, sqlx::Error> {
        sqlx::query_as!(
            UserSession,
            r#"
            SELECT id, user_id, device_id, refresh_token_hash, previous_refresh_token_hash,
                   current_access_token_id, user_agent, ip_address, expires_at, revoked_at,
                   created_at, updated_at
            FROM user_sessions
            WHERE previous_refresh_token_hash = $1
            "#,
            previous_refresh_token_hash,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Whether `id` is a session that is neither revoked nor expired — the
    /// check every authenticated request (REST or WS) must pass, since a
    /// cryptographically valid, unexpired access token alone doesn't reflect
    /// revocation (`docs/security/security-model.md` §3.1): the JWT is
    /// stateless and knows nothing of a logout/reuse-detection revoke that
    /// happened after it was issued.
    pub async fn is_active(&self, id: Id) -> Result<bool, sqlx::Error> {
        let row = sqlx::query!(
            r#"SELECT EXISTS(
                SELECT 1 FROM user_sessions
                WHERE id = $1 AND revoked_at IS NULL AND expires_at > now()
            ) AS "exists!""#,
            id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.exists)
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<UserSession>, sqlx::Error> {
        sqlx::query_as!(
            UserSession,
            r#"
            SELECT id, user_id, device_id, refresh_token_hash, previous_refresh_token_hash,
                   current_access_token_id, user_agent, ip_address, expires_at, revoked_at,
                   created_at, updated_at
            FROM user_sessions
            WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Refresh token rotation: replaces the stored hash, access-token id and
    /// expiry on the *same* session row in one statement, so the previous
    /// refresh token is immediately unusable (`find_active_by_refresh_hash`
    /// will no longer match it) without needing a separate revoke step.
    /// `previous_refresh_token_hash` is set from the row's pre-update
    /// `refresh_token_hash` (standard SQL `SET` semantics — no extra
    /// parameter needed), so a replay of this now-stale token can later be
    /// recognized by `find_by_previous_hash` instead of looking identical to
    /// a token that never existed.
    pub async fn rotate(
        &self,
        id: Id,
        new_refresh_token_hash: &str,
        new_access_token_id: Id,
        new_expires_at: OffsetDateTime,
    ) -> Result<UserSession, sqlx::Error> {
        sqlx::query_as!(
            UserSession,
            r#"
            UPDATE user_sessions
            SET previous_refresh_token_hash = refresh_token_hash,
                refresh_token_hash = $2,
                current_access_token_id = $3,
                expires_at = $4,
                updated_at = now()
            WHERE id = $1 AND revoked_at IS NULL
            RETURNING id, user_id, device_id, refresh_token_hash, previous_refresh_token_hash,
                      current_access_token_id, user_agent, ip_address, expires_at, revoked_at,
                      created_at, updated_at
            "#,
            id,
            new_refresh_token_hash,
            new_access_token_id,
            new_expires_at,
        )
        .fetch_one(self.pool)
        .await
    }

    pub async fn revoke(&self, id: Id) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"UPDATE user_sessions SET revoked_at = now(), updated_at = now() WHERE id = $1"#,
            id,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Revokes every still-active session for a user — "log out everywhere"
    /// (`docs/security/security-model.md` §5), not just the caller's own
    /// session id.
    pub async fn revoke_all_for_user(&self, user_id: Id) -> Result<(), sqlx::Error> {
        sqlx::query!(
            r#"UPDATE user_sessions SET revoked_at = now(), updated_at = now()
               WHERE user_id = $1 AND revoked_at IS NULL"#,
            user_id,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}
