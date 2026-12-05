# Namphar VC — Database Entity-Relationship Design

PostgreSQL is Namphar VC's single system of record, accessed exclusively through
compile-time-checked SQLx queries in `crates/database` (see
`docs/security/security-model.md` for why this matters for SQL-injection prevention).

## Conventions used throughout this schema

- **Primary keys are UUID** everywhere (specifically UUID v7 — time-sortable, generated
  application-side in `crates/common` — so that primary keys are both globally unique and
  roughly chronologically sortable without a separate `created_at`-based secondary sort
  for "recent first" listings).
- **Soft deletion** (`deleted_at TIMESTAMPTZ NULL`) is used for user-facing content that
  should be reversible/auditable rather than destroyed outright: `users`, `messages`,
  `conversations`, `servers`. Hard deletion (real `DELETE`) is used for ephemeral or
  purely derivative rows where there is no product reason to retain a tombstone:
  `user_sessions`, `devices`, `message_reactions`, `voice_channel_members`,
  `call_participants`, `notifications`.
- **Every table has `created_at TIMESTAMPTZ NOT NULL DEFAULT now()`**; tables whose rows
  are mutated post-creation also carry `updated_at TIMESTAMPTZ NOT NULL DEFAULT now()`
  (bumped by the application layer, not a DB trigger, to keep write paths explicit and
  testable).
- **Foreign keys use `ON DELETE CASCADE` only where child rows have no independent
  lifecycle meaning** (e.g. `conversation_members` rows die with their `conversation`);
  anywhere a historical/audit record should survive its parent's soft-deletion,
  cascading hard-deletes are deliberately *not* used.
- **Pagination of unbounded collections — especially `messages` — never loads full
  history.** See §8.

## 1. Domain: Identity

```mermaid
erDiagram
    users ||--o{ user_sessions : "has"
    users ||--o{ devices : "registers"
    users ||--|| user_profiles : "has"
    users ||--|| user_settings : "has"

    users {
        uuid id PK
        text username UK
        text email UK
        text password_hash "Argon2id"
        text display_name
        boolean is_active
        timestamptz deleted_at "soft delete"
        timestamptz created_at
        timestamptz updated_at
    }

    user_profiles {
        uuid user_id PK_FK
        text avatar_url
        text banner_url
        text bio
        timestamptz created_at
        timestamptz updated_at
    }

    user_sessions {
        uuid id PK
        uuid user_id FK
        uuid device_id FK
        text refresh_token_hash "hashed, never stored plaintext"
        text previous_refresh_token_hash "prior hash, for reuse detection on rotation"
        text ip_address
        text user_agent
        timestamptz expires_at
        timestamptz revoked_at "null = active"
        timestamptz created_at
    }

    devices {
        uuid id PK
        uuid user_id FK
        text device_name
        text platform "windows | linux"
        text public_key "reserved for future E2EE device keys"
        timestamptz last_seen_at
        timestamptz created_at
    }

    user_settings {
        uuid user_id PK_FK
        jsonb notification_prefs "legacy/compat; see notification_preferences table"
        text theme
        jsonb misc "future-proofing bag of simple prefs"
        timestamptz updated_at
    }
```

Notes:

- `users.email` and `users.username` are unique (partial unique index excluding
  soft-deleted rows, i.e. `UNIQUE (username) WHERE deleted_at IS NULL`, so a deleted
  account's username/email can be reused).
- `user_sessions` models one row per **refresh-token-bearing session**, bound to a
  `device_id`. Revocation (logout, "log out other devices"/"log out everywhere", password
  change) is a targeted `UPDATE user_sessions SET revoked_at = now()` rather than a
  delete, preserving an audit trail. Indexed on `(user_id, revoked_at)` for "list active
  sessions" and on `refresh_token_hash` for O(1) lookup during token refresh.
  `previous_refresh_token_hash` records the hash each rotation just replaced (set from
  the row's own pre-update value, so rotation stays a single-row `UPDATE`), indexed
  separately, so a replayed stale refresh token can be recognized as reuse — distinct from
  "never existed" — and the session revoked (`docs/security/security-model.md` §5).
- `devices.public_key` is reserved, unused today — a deliberate placeholder so a future
  E2EE design (per-device key material) has a natural home without a schema migration
  that touches unrelated tables (see `docs/security/security-model.md`, §"Designing for
  future E2EE").
- Index: `devices(user_id)`, `user_sessions(user_id)`, `user_sessions(device_id)`,
  `user_sessions(previous_refresh_token_hash) WHERE previous_refresh_token_hash IS NOT NULL`.
- `user_profiles` holds only the fields a user *edits* after registration
  (`PATCH /users/me`, avatar upload) — `display_name` lives on `users` itself (set at
  registration, editable via the same `PATCH /users/me`). No `user_profiles` row exists
  until the caller sets a bio or avatar at least once; `avatar_url`/`bio` are `null`
  until then, not a row-per-user invariant the backend maintains (same pattern as
  `notification_preferences` below).

## 2. Domain: Messaging

```mermaid
erDiagram
    conversations ||--o{ conversation_members : "has"
    conversations ||--o{ messages : "contains"
    users ||--o{ conversation_members : "joins"
    users ||--o{ messages : "authors"
    messages ||--o{ message_attachments : "has"
    messages ||--o{ message_reactions : "has"
    messages ||--o{ message_receipts : "has"
    users ||--o{ message_reactions : "reacts"
    users ||--o{ message_receipts : "acks"

    conversations {
        uuid id PK
        text kind "direct | group"
        text name "null for direct conversations"
        uuid server_id FK "null for a plain DM outside any server"
        uuid created_by FK
        timestamptz last_message_at "denormalized, for ordering"
        timestamptz deleted_at
        timestamptz created_at
    }

    conversation_members {
        uuid conversation_id PK_FK
        uuid user_id PK_FK
        text role "member | admin (conversation-local)"
        uuid last_read_message_id FK "drives unread counters"
        timestamptz muted_until
        timestamptz joined_at
    }

    messages {
        uuid id PK
        uuid conversation_id FK
        uuid author_id FK
        text body
        text content_type "text | system"
        uuid edited_from "self-ref, null unless edited"
        boolean is_edited
        timestamptz deleted_at "soft delete; tombstone shown in UI"
        timestamptz created_at "keyset pagination cursor"
    }

    message_attachments {
        uuid id PK
        uuid message_id FK
        text url
        text mime_type
        bigint size_bytes
        int width
        int height
        timestamptz created_at
    }

    message_reactions {
        uuid message_id PK_FK
        uuid user_id PK_FK
        text emoji PK
        timestamptz created_at
    }

    message_receipts {
        uuid message_id PK_FK
        uuid user_id PK_FK
        text status "delivered | read"
        timestamptz created_at
    }
```

Notes:

- `conversations.kind = 'direct'` enforces (via a partial unique index on the sorted pair
  of member IDs, maintained at the application layer since Postgres can't trivially
  unique-index "the pair of rows in a child table") that two users have at most one
  direct conversation between them — new direct messages reuse it rather than creating
  duplicates.
- `conversation_members(conversation_id, user_id)` is the composite primary key;
  additional index on `(user_id)` alone to efficiently answer "list my conversations."
- `messages` is the highest-volume table in the schema and is **indexed for keyset
  pagination**: a composite index on `(conversation_id, created_at DESC, id DESC)`
  supports "give me the next page of messages before cursor X" without a full scan or an
  expensive `OFFSET`. See §8 for the pagination contract.
- `message_attachments`, `message_reactions` are intentionally hard-deleted when their
  parent message is (logically) removed from view — they carry no independent retention
  requirement — whereas the `messages` row itself is soft-deleted (`deleted_at`) so edit
  history / moderation audit and "this message was deleted" tombstone rendering remain
  possible.
- `messages.content` (Phase 5 message search, `GET /messages/search`) is indexed with a
  GIN index over `to_tsvector('english', content)` — a concrete query pattern that needed
  it, per this doc's own precedent in the Notifications domain below. A soft-deleted
  message's `content` is already `NULL` (cleared by the delete itself), so tombstones are
  excluded from the index/search results without any extra filtering being load-bearing.
- `message_receipts` uses `(message_id, user_id)` as PK with `status` upgradeable from
  `delivered` to `read` via `UPSERT ... ON CONFLICT DO UPDATE`, which is also what gives
  the `message.delivered`/`message.read` WebSocket events their idempotency (see
  `docs/api/websocket-events.md`).
- `conversation_members.last_read_message_id` plus a `COUNT` of
  `messages.created_at > (that message's created_at)` is how per-conversation unread
  counters are computed without a separately maintained counter column that could drift.

## 3. Domain: Voice

```mermaid
erDiagram
    servers ||--o{ voice_channels : "owns"
    voice_channels ||--o{ voice_channel_members : "has"
    users ||--o{ voice_channel_members : "joins"
    users ||--o{ calls : "initiates"
    calls ||--o{ call_participants : "has"
    users ||--o{ call_participants : "participates"

    voice_channels {
        uuid id PK
        uuid server_id FK "NOT NULL - persistent channels always belong to a server"
        text name
        uuid created_by FK "the server owner who created it"
        int max_participants "locked default: 20"
        text sfu_room_name "LiveKit room identifier"
        timestamptz closed_at "null unless the owner deleted the channel"
        timestamptz created_at
    }

    voice_channel_members {
        uuid channel_id PK_FK
        uuid user_id PK_FK
        boolean is_muted
        boolean is_speaking "last known, best-effort, from SFU events"
        timestamptz joined_at
    }

    calls {
        uuid id PK
        uuid caller_id FK
        uuid callee_id FK
        text status "ringing | accepted | rejected | ended | missed"
        timestamptz accepted_at
        timestamptz ended_at
        timestamptz created_at
    }

    call_participants {
        uuid call_id PK_FK
        uuid user_id PK_FK
        text role "caller | callee"
        timestamptz joined_at
        timestamptz left_at
    }
```

Notes:

- **Design note (Phase 4):** this table was previously named `voice_rooms`, with a
  nullable `server_id` and auto-close-on-empty semantics (an ad-hoc, any-user-creates-it
  meeting-room model). It is now `voice_channels`: a **persistent**, TS3/Discord-style
  voice channel that always belongs to a `server` (`server_id` is `NOT NULL`) and is
  **never** deleted just because its member count reaches zero — see
  `docs/architecture/voice-architecture.md` §2.1 and `docs/roadmap.md` Phase 4 for the
  full rationale. `closed_at` now means "the owner explicitly deleted this channel," not
  "everyone left."
- A `voice_channel_members` row is deleted (not soft-deleted) when a user leaves — unlike
  the channel itself, per-join membership has no retention requirement.
- `voice_channels.max_participants` defaults to and is capped at **20** at the application
  layer (`crates/voice`); the column exists (rather than a hardcoded constant) so a future
  per-deployment or per-channel-tier override is possible without a schema change, while
  the default remains the locked spec value.
- `voice_channels.sfu_room_name` is the LiveKit-side room identifier the backend's
  `SfuAdapter` implementation created/addresses — kept distinct from the Namphar VC `id` so
  the SFU-facing naming can evolve (or be namespaced per tenant in Mode B) independently
  of the primary key.
- `calls` models 1:1 calls distinctly from `voice_channels`/group voice — `call_participants`
  is really a 2-row join table per call (caller + callee) kept symmetric with
  `voice_channel_members`'s shape for consistency, and to give room for a future "escalate
  a 1:1 call into a group channel" feature to reuse the same participant-tracking pattern.
- Indexes: `voice_channel_members(channel_id)`, `voice_channel_members(user_id)`,
  `voice_channels(server_id)` (list a server's channels), `calls(caller_id)`,
  `calls(callee_id)`, `calls(status)` (for "any active call for this user" checks before
  allowing a new call to be placed).

## 4. Domain: Notifications

```mermaid
erDiagram
    users ||--o{ notifications : "receives"
    users ||--|| notification_preferences : "configures"

    notifications {
        uuid id PK
        uuid user_id FK
        text kind "mention | direct_message | call_missed (impl.); reaction | system (reserved)"
        jsonb payload "denormalized context: conversation_id, message_id, etc."
        timestamptz read_at "null = unread"
        timestamptz created_at
    }

    notification_preferences {
        uuid user_id PK_FK
        boolean mentions_enabled
        boolean direct_messages_enabled
        boolean calls_enabled
        timestamptz updated_at
    }
```

Notes:

- `notifications.payload` is a `jsonb` bag rather than a wide set of nullable foreign
  keys, since the set of notification `kind`s (and the context each needs) is expected to
  grow (Phase 5 adds several); indexed with a GIN index only if/when a concrete query
  pattern needs to filter inside the payload — the primary access pattern is "my unread
  notifications, newest first," served by `(user_id, read_at, created_at DESC)`.
- `kind` has no CHECK constraint in migration 0004 — the three values Phase 5's
  `crates/notifications` actually creates (`mention`, `direct_message`, `call_missed`)
  are an application-level contract, not an enforced one. `reaction`/`system` are
  reserved for a later phase, not created today.
- `notification_preferences` is one row per user (`user_id` is both PK and FK), distinct
  from the coarser `user_settings.notification_prefs` JSON bag in the Identity domain —
  this table holds the stable, structured, queried-by-the-backend notification routing
  decision (should a push/WS notification even be generated for this event), while
  `user_settings` is more of a client-convenience preferences store. Keeping them
  separate avoids the backend needing to parse an arbitrary JSON blob to decide whether to
  create a `notifications` row. No row is auto-created at registration; absence is
  treated as "all enabled" (`crates/notifications::get_preferences`'s default) rather
  than a row-per-user invariant the backend must maintain.
- The migration 0004 schema has no `delivery_mode` column on `notification_preferences`
  (an earlier version of this diagram showed one) — the three boolean toggles above are
  the only routing decision implemented; a future `delivery_mode` (push vs. WS-only vs.
  none) would be a new migration, not a doc fix, if it's ever needed.

## 5. Domain: Administration

```mermaid
erDiagram
    users ||--o{ servers : "creates"
    servers ||--o{ server_members : "has"
    users ||--o{ server_members : "joins"
    servers ||--o{ roles : "defines"
    roles ||--o{ role_permissions : "grants"
    permissions ||--o{ role_permissions : "granted via"
    server_members }o--o{ roles : "assigned"

    servers {
        uuid id PK
        text name
        text slug UK
        uuid owner_id FK
        timestamptz deleted_at
        timestamptz created_at
    }

    server_members {
        uuid server_id PK_FK
        uuid user_id PK_FK
        text nickname
        timestamptz joined_at
    }

    roles {
        uuid id PK
        uuid server_id FK
        text name
        int priority "higher = takes precedence on conflicts"
        timestamptz created_at
    }

    permissions {
        uuid id PK
        text code UK "e.g. 'messages.delete_any', 'voice.kick_member'"
        text description
    }

    role_permissions {
        uuid role_id PK_FK
        uuid permission_id PK_FK
    }

    member_roles {
        uuid server_id PK_FK
        uuid user_id PK_FK
        uuid role_id PK_FK
    }
```

Notes:

- `servers` is the tenant/community unit referenced by `conversations.server_id` and
  `voice_channels.server_id` in the domains above, and is the unit of **tenant isolation**
  for Mode B hosted deployments (see `docs/architecture/deployment.md`, §2.2): every
  tenant-scoped query is filtered by the caller's authorized `server_id` set.
- `permissions` is a small, mostly-static lookup table of permission codes (seeded by
  migration, not user-editable); `roles` are per-server, with `role_permissions` as the
  many-to-many grant table and `member_roles` (a genuine many-to-many join table, since a
  member can hold multiple roles and a role applies to multiple members) assigning roles
  to members. This is the standard RBAC shape and is what `crates/security`'s
  permission-check helpers query (typically as one indexed join) before allowing
  moderation-class actions (delete another user's message, kick a voice-room
  participant, edit server settings).
- `servers.slug` is unique and is what a human-shareable invite/join link encodes (paired
  with a separate, time-limited invite-token mechanism not modeled as its own table here
  since it is out of the locked table list, but would naturally live beside
  `server_members`).
- Indexes: `server_members(user_id)` (list of servers a user belongs to),
  `roles(server_id)`, `role_permissions(role_id)`, `member_roles(user_id)`,
  `member_roles(server_id, user_id)`.

## 6. Cross-Domain Relationships (summary)

```mermaid
erDiagram
    servers ||--o{ conversations : "scopes (nullable)"
    servers ||--o{ voice_channels : "owns (required)"
    conversations ||--o{ messages : "contains"
    users ||--o{ conversations : "creates"
    users ||--o{ calls : "initiates/receives"
    users ||--o{ notifications : "receives"
    users ||--o{ server_members : "belongs to"
```

A `conversation` may exist either scoped to a `server` (a community's text channel) or
unscoped (a plain direct message between two users who share no server) —
`conversations.server_id` is nullable to support this. `voice_channels.server_id`, by
contrast, is **required**: a persistent voice channel only ever exists as part of a
server's channel list (see §3's design note) — there is no unscoped/ad-hoc voice channel
in this model, unlike the still-unscoped 1:1 `calls`.

## 7. Soft-Deletion Summary

| Table | Deletion style | Rationale |
|---|---|---|
| `users` | Soft (`deleted_at`) | Preserve referential integrity for historical messages/calls authored by a now-deleted account; UI renders "deleted user" |
| `conversations` | Soft (`deleted_at`) | Allow "leave/archive" semantics and moderation undo |
| `messages` | Soft (`deleted_at`) | Tombstone rendering, edit/delete audit trail, moderation review |
| `servers` | Soft (`deleted_at`) | Allow recovery window before permanent purge job |
| `voice_channels` | Soft (`closed_at`) | Owner-deleted channels keep a recovery window / audit trail, consistent with `conversations`; **not** set merely because the channel emptied out (see §3) |
| `user_sessions` | Hard delete on cleanup job; `revoked_at` for logical revocation | Expired/old sessions are pure noise once well past expiry |
| `devices`, `message_reactions`, `message_attachments`, `voice_channel_members`, `call_participants`, `notifications` | Hard delete | No product requirement to retain a tombstone; these are derivative/ephemeral records |

A scheduled cleanup job (owned by `services/api-server`'s background-task set) is
responsible for eventually hard-deleting soft-deleted rows past a retention window, and
for hard-deleting expired `user_sessions` — this keeps the soft-delete columns from
becoming an unbounded append-only history.

## 8. Pagination Strategy for Messages (and other unbounded collections)

**Messages are never loaded as a full conversation history.** The `messages` table is the
one place in the schema explicitly engineered around a pagination contract, because it is
the only table expected to grow unbounded and be read constantly:

- **Keyset (a.k.a. cursor/seek) pagination**, not offset pagination. A page request
  looks like: "give me up to N messages in conversation C with
  `(created_at, id) < (cursor_created_at, cursor_id)`, ordered by `created_at DESC, id
  DESC`." The supporting index is the composite
  `(conversation_id, created_at DESC, id DESC)` index named in §2.
- The **tie-break on `id`** matters because `created_at` alone is not guaranteed unique
  (two messages can share a timestamp at typical clock resolution); pairing it with the
  UUIDv7 `id` (which is itself time-ordered) gives a total, stable order without needing
  a separate monotonic sequence column.
- This is an `O(log n + page_size)` index range scan regardless of how deep into history
  a client pages, unlike `OFFSET`-based pagination which degrades linearly with offset
  depth — important because popular/old conversations can accumulate very large message
  counts.
- The same keyset approach (cursor = last-seen `created_at`/`id`) is reused for
  `notifications` ("unread notifications, newest first, paged") for the same reason —
  any list that can grow large and is read incrementally follows this pattern rather than
  introducing bespoke pagination per endpoint. See `docs/api/rest-api.md` for how the
  cursor is represented at the REST layer, and
  `docs/architecture/system-design.md` §5 for how reconnection-driven catch-up reuses the
  same cursor concept for the WebSocket event stream.
