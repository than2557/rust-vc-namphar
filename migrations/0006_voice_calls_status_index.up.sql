-- Supports "does this user have an active call?" checks in crates/voice
-- before a new 1:1 call can be placed (docs/database/erd.md §3).
CREATE INDEX IF NOT EXISTS idx_calls_status ON calls (status);
