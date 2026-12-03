-- Voice domain: group voice rooms and 1:1 calls
CREATE TABLE voice_rooms (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id     UUID REFERENCES conversations (id) ON DELETE CASCADE,
    name                TEXT NOT NULL,
    livekit_room_name   TEXT NOT NULL,
    max_participants    INT NOT NULL DEFAULT 20 CHECK (max_participants > 0 AND max_participants <= 20),
    is_locked           BOOLEAN NOT NULL DEFAULT FALSE,
    created_by          UUID REFERENCES users (id) ON DELETE SET NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at           TIMESTAMPTZ
);

CREATE UNIQUE INDEX uq_voice_rooms_livekit_room_name ON voice_rooms (livekit_room_name);

CREATE TABLE voice_room_members (
    voice_room_id   UUID NOT NULL REFERENCES voice_rooms (id) ON DELETE CASCADE,
    user_id         UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role            TEXT NOT NULL DEFAULT 'participant' CHECK (role IN ('host', 'moderator', 'participant')),
    is_muted        BOOLEAN NOT NULL DEFAULT FALSE,
    joined_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    left_at         TIMESTAMPTZ,
    PRIMARY KEY (voice_room_id, user_id)
);

CREATE TABLE calls (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    caller_id   UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    callee_id   UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    status      TEXT NOT NULL DEFAULT 'ringing' CHECK (status IN ('ringing', 'accepted', 'rejected', 'ended', 'missed')),
    started_at  TIMESTAMPTZ,
    ended_at    TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_calls_caller_id ON calls (caller_id);
CREATE INDEX idx_calls_callee_id ON calls (callee_id);

CREATE TABLE call_participants (
    call_id     UUID NOT NULL REFERENCES calls (id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    joined_at   TIMESTAMPTZ,
    left_at     TIMESTAMPTZ,
    PRIMARY KEY (call_id, user_id)
);
