//! Row types mapped directly from the `identity` domain tables. Only the
//! columns needed by Phase 1 (auth) are modeled so far; later phases add
//! models for messaging, voice and administration as those features land.

use namphar_vc_common::Id;
use time::OffsetDateTime;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct User {
    pub id: Id,
    pub username: String,
    pub email: String,
    pub password_hash: String,
    pub display_name: String,
    pub is_active: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

/// A user's optional, editable profile fields (Phase 5 — profile editing).
/// No row exists until the user sets a bio or avatar at least once; absence
/// is treated as "nothing set" by callers, not as a row-per-user invariant
/// the backend must maintain (same pattern as `NotificationPreferences`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserProfile {
    pub user_id: Id,
    pub avatar_url: Option<String>,
    pub banner_url: Option<String>,
    pub bio: Option<String>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Device {
    pub id: Id,
    pub user_id: Id,
    pub name: String,
    pub platform: String,
    pub push_token: Option<String>,
    pub last_seen_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserSession {
    pub id: Id,
    pub user_id: Id,
    pub device_id: Option<Id>,
    pub refresh_token_hash: String,
    /// The hash this session's `refresh_token_hash` replaced on its last
    /// rotation, if any — lets a replayed, already-rotated refresh token be
    /// recognized as reuse instead of just "not found" (`SessionRepository::rotate`).
    pub previous_refresh_token_hash: Option<String>,
    pub current_access_token_id: Option<Id>,
    pub user_agent: Option<String>,
    pub ip_address: Option<String>,
    pub expires_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Conversation {
    pub id: Id,
    pub kind: String,
    pub name: Option<String>,
    pub topic: Option<String>,
    pub owner_id: Option<Id>,
    pub server_id: Option<Id>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

/// A conversation row joined with the caller's unread count and, for direct
/// conversations, the other member's identity — exactly what
/// `GET /conversations` needs to render a conversation list without N+1
/// follow-up requests.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ConversationSummary {
    pub id: Id,
    pub kind: String,
    pub name: Option<String>,
    pub server_id: Option<Id>,
    pub created_at: OffsetDateTime,
    pub last_message_at: Option<OffsetDateTime>,
    pub unread_count: i64,
    pub member_count: i64,
    pub other_user_id: Option<Id>,
    pub other_username: Option<String>,
    pub other_display_name: Option<String>,
}

/// A `conversation_members` row joined with the user's identity — what
/// `GET /conversations/{id}/members` needs (`docs/api/rest-api.md`
/// §Conversations).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ConversationMembership {
    pub user_id: Id,
    pub username: String,
    pub role: String,
    pub joined_at: OffsetDateTime,
}

/// A 1:1 voice call (Phase 3). `started_at` holds the moment the callee
/// accepted — exposed to the API as `accepted_at` (see
/// `docs/database/erd.md` §3 vs. this migration's actual column name; kept
/// as a DTO-layer rename rather than a schema migration, matching the
/// `content`/`body` precedent in `Message`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Call {
    pub id: Id,
    pub caller_id: Id,
    pub callee_id: Id,
    pub status: String,
    pub started_at: Option<OffsetDateTime>,
    pub ended_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// A server: the minimal Phase 4 Administration-domain surface (owner-only
/// moderation) needed to host a persistent voice-channel list — see
/// `docs/database/erd.md` §5 and `docs/roadmap.md` Phase 4's design note.
/// Full per-server roles/permissions are Phase 6 work.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Server {
    pub id: Id,
    pub name: String,
    pub owner_id: Option<Id>,
    pub icon_url: Option<String>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A persistent, TS3-style voice channel (Phase 4). Replaces the early,
/// unused `voice_rooms` schema from migration 0003 — see
/// `docs/database/erd.md` §3's design note.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VoiceChannel {
    pub id: Id,
    pub server_id: Id,
    pub name: String,
    pub sfu_room_name: String,
    pub max_participants: i32,
    pub created_by: Option<Id>,
    pub created_at: OffsetDateTime,
    pub closed_at: Option<OffsetDateTime>,
}

/// A user's current membership of a voice channel. Deleted (not
/// soft-deleted) on leave — see `docs/database/erd.md` §3/§7.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VoiceChannelMember {
    pub channel_id: Id,
    pub user_id: Id,
    pub is_muted: bool,
    pub is_speaking: bool,
    pub joined_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Message {
    pub id: Id,
    pub conversation_id: Id,
    pub sender_id: Option<Id>,
    pub reply_to_message_id: Option<Id>,
    pub message_type: String,
    pub content: Option<String>,
    pub edited_at: Option<OffsetDateTime>,
    pub deleted_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// A `message_attachments` row — `docs/database/erd.md` §2. `storage_path`
/// is a server-generated opaque filename (never derived from
/// client-supplied `file_name`), per the no-path-traversal requirement in
/// `docs/security/security-model.md` §8.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MessageAttachment {
    pub id: Id,
    pub message_id: Id,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub storage_path: String,
    pub created_at: OffsetDateTime,
}

/// One emoji's aggregated reaction count on a message, plus whether a
/// specific viewer (the query's caller) is among the reactors — exactly
/// what `MessageDto.reactions` needs, batched across a page of messages in
/// one query rather than N+1 (`MessageRepository::reactions_for_messages`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MessageReactionSummary {
    pub message_id: Id,
    pub emoji: String,
    pub count: i64,
    pub me: bool,
}

/// A `notifications` row (Phase 5 — `docs/database/erd.md` §4). `kind` has
/// no CHECK constraint in the schema; `crates/notifications` treats
/// `"mention" | "direct_message" | "call_missed"` as the current
/// application-level contract. `payload` is an arbitrary JSONB bag so new
/// kinds don't need schema churn.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Notification {
    pub id: Id,
    pub user_id: Id,
    pub kind: String,
    pub payload: serde_json::Value,
    pub read_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// A `notification_preferences` row. No row is created at registration
/// (`UserRepository::create` doesn't insert one) — absence means "all
/// enabled", handled by `crates/notifications::get_preferences`'s default,
/// not by a row-per-user invariant.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct NotificationPreferences {
    pub user_id: Id,
    pub mentions_enabled: bool,
    pub direct_messages_enabled: bool,
    pub calls_enabled: bool,
    pub updated_at: OffsetDateTime,
}
