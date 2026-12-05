-- Message search (Phase 5): a GIN index over a functional `to_tsvector`
-- expression, so `MessageRepository::search`'s `@@` match can use an index
-- scan instead of a sequential scan — the repository's query must use the
-- exact same `to_tsvector('english', content)` expression for Postgres to
-- recognize and use this index.
CREATE INDEX idx_messages_content_fts ON messages USING GIN (to_tsvector('english', content));
