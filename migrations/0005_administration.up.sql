-- Administration domain: servers, membership, roles, permissions
CREATE TABLE servers (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name        TEXT NOT NULL,
    owner_id    UUID REFERENCES users (id) ON DELETE SET NULL,
    icon_url    TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE roles (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    server_id   UUID NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (server_id, name)
);

CREATE TABLE server_members (
    server_id   UUID NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role_id     UUID REFERENCES roles (id) ON DELETE SET NULL,
    joined_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (server_id, user_id)
);

CREATE TABLE permissions (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    key         TEXT NOT NULL UNIQUE,
    description TEXT
);

CREATE TABLE role_permissions (
    role_id         UUID NOT NULL REFERENCES roles (id) ON DELETE CASCADE,
    permission_id   UUID NOT NULL REFERENCES permissions (id) ON DELETE CASCADE,
    PRIMARY KEY (role_id, permission_id)
);

-- Now that servers exists, wire the forward reference from conversations
ALTER TABLE conversations
    ADD CONSTRAINT fk_conversations_server FOREIGN KEY (server_id) REFERENCES servers (id) ON DELETE CASCADE;

CREATE INDEX idx_conversations_server_id ON conversations (server_id);

INSERT INTO permissions (key, description) VALUES
    ('messages.send', 'Send messages in a conversation'),
    ('messages.manage', 'Edit or delete other members'' messages'),
    ('voice.join', 'Join voice rooms'),
    ('voice.moderate', 'Mute/kick voice room participants'),
    ('server.manage', 'Manage server settings, roles and members');
