-- Refresh-token reuse detection (`docs/security/security-model.md` §5):
-- `SessionRepository::rotate` overwrites `refresh_token_hash` in place, so a
-- replayed (already-rotated) token used to be indistinguishable from a token
-- that never existed. Recording the immediately-preceding hash lets
-- `crates/auth::refresh` recognize a replay and revoke the session instead of
-- just rejecting it.
ALTER TABLE user_sessions ADD COLUMN previous_refresh_token_hash TEXT;

CREATE INDEX idx_user_sessions_previous_refresh_token_hash
    ON user_sessions (previous_refresh_token_hash)
    WHERE previous_refresh_token_hash IS NOT NULL;
