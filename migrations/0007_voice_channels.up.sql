-- Corrective migration for Phase 4 (docs/roadmap.md's design note): drops the
-- early, forward-looking `voice_rooms`/`voice_room_members` tables from
-- 0003_voice (conversation_id-scoped, is_locked, per-member role — unused by
-- any Phase 3 code) and replaces them with persistent, server-owned
-- `voice_channels`/`voice_channel_members` per docs/database/erd.md §3.
DROP TABLE IF EXISTS voice_room_members;
DROP TABLE IF EXISTS voice_rooms;

CREATE TABLE voice_channels (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    server_id           UUID NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name                TEXT NOT NULL,
    sfu_room_name       TEXT NOT NULL,
    max_participants    INT NOT NULL DEFAULT 20 CHECK (max_participants > 0 AND max_participants <= 20),
    created_by          UUID REFERENCES users (id) ON DELETE SET NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at           TIMESTAMPTZ
);

CREATE UNIQUE INDEX uq_voice_channels_sfu_room_name ON voice_channels (sfu_room_name);
CREATE INDEX idx_voice_channels_server_id ON voice_channels (server_id);

CREATE TABLE voice_channel_members (
    channel_id      UUID NOT NULL REFERENCES voice_channels (id) ON DELETE CASCADE,
    user_id         UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    is_muted        BOOLEAN NOT NULL DEFAULT FALSE,
    is_speaking     BOOLEAN NOT NULL DEFAULT FALSE,
    joined_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, user_id)
);

CREATE INDEX idx_voice_channel_members_channel_id ON voice_channel_members (channel_id);
CREATE INDEX idx_voice_channel_members_user_id ON voice_channel_members (user_id);
