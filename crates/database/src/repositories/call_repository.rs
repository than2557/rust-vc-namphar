use namphar_vc_common::Id;
use sqlx::PgPool;

use crate::models::Call;

pub struct CallRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> CallRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    /// Creates a new `ringing` call plus both `call_participants` rows (the
    /// caller joins immediately; the callee's `joined_at` is set on accept).
    pub async fn create(&self, id: Id, caller_id: Id, callee_id: Id) -> Result<Call, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let call = sqlx::query_as!(
            Call,
            r#"
            INSERT INTO calls (id, caller_id, callee_id, status)
            VALUES ($1, $2, $3, 'ringing')
            RETURNING id, caller_id, callee_id, status, started_at, ended_at, created_at
            "#,
            id,
            caller_id,
            callee_id,
        )
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query!(
            r#"INSERT INTO call_participants (call_id, user_id, joined_at) VALUES ($1, $2, now())"#,
            id,
            caller_id,
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query!(
            r#"INSERT INTO call_participants (call_id, user_id) VALUES ($1, $2)"#,
            id,
            callee_id,
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(call)
    }

    pub async fn find_by_id(&self, id: Id) -> Result<Option<Call>, sqlx::Error> {
        sqlx::query_as!(
            Call,
            r#"
            SELECT id, caller_id, callee_id, status, started_at, ended_at, created_at
            FROM calls WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Whether `user_id` is caller or callee on a call that is still
    /// `ringing` or `accepted` — checked before placing a new call (busy
    /// check per `docs/api/rest-api.md` §Voice).
    pub async fn has_active_call(&self, user_id: Id) -> Result<bool, sqlx::Error> {
        let row = sqlx::query!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM calls
                WHERE status IN ('ringing', 'accepted')
                  AND (caller_id = $1 OR callee_id = $1)
            ) AS "exists!"
            "#,
            user_id,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(row.exists)
    }

    /// Transitions a `ringing` call to `accepted`, guarded against a
    /// concurrent accept/reject/end race (returns `None` if the call was no
    /// longer `ringing`).
    pub async fn accept(&self, id: Id) -> Result<Option<Call>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let call = sqlx::query_as!(
            Call,
            r#"
            UPDATE calls SET status = 'accepted', started_at = now()
            WHERE id = $1 AND status = 'ringing'
            RETURNING id, caller_id, callee_id, status, started_at, ended_at, created_at
            "#,
            id,
        )
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(call) = &call {
            sqlx::query!(
                r#"
                UPDATE call_participants SET joined_at = now()
                WHERE call_id = $1 AND user_id = $2 AND joined_at IS NULL
                "#,
                id,
                call.callee_id,
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(call)
    }

    /// Transitions a `ringing` call to `rejected`.
    pub async fn reject(&self, id: Id) -> Result<Option<Call>, sqlx::Error> {
        sqlx::query_as!(
            Call,
            r#"
            UPDATE calls SET status = 'rejected', ended_at = now()
            WHERE id = $1 AND status = 'ringing'
            RETURNING id, caller_id, callee_id, status, started_at, ended_at, created_at
            "#,
            id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Ends a `ringing` or `accepted` call, moving it to `new_status`
    /// (`"missed"` for a cancelled-while-ringing call, `"ended"` otherwise)
    /// and marking both participants as having left.
    pub async fn end(&self, id: Id, new_status: &str) -> Result<Option<Call>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let call = sqlx::query_as!(
            Call,
            r#"
            UPDATE calls SET status = $2, ended_at = now()
            WHERE id = $1 AND status IN ('ringing', 'accepted')
            RETURNING id, caller_id, callee_id, status, started_at, ended_at, created_at
            "#,
            id,
            new_status,
        )
        .fetch_optional(&mut *tx)
        .await?;

        if call.is_some() {
            sqlx::query!(
                r#"
                UPDATE call_participants SET left_at = now()
                WHERE call_id = $1 AND left_at IS NULL
                "#,
                id,
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(call)
    }
}
