//! Small wrapper so call sites don't sprinkle `time::OffsetDateTime` imports.

use time::OffsetDateTime;

/// Current UTC instant, used for all `created_at` / `updated_at` columns.
pub fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}
