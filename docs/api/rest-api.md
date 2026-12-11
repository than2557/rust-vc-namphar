# Namphar VC — REST API Reference

Base path: **`/api/v1`**, served behind Caddy over HTTPS (see
`docs/architecture/deployment.md`). All request/response bodies are JSON
(`Content-Type: application/json`) unless explicitly noted (file upload endpoints use
`multipart/form-data`).

## Conventions

### Authentication

Every endpoint except `POST /auth/register` and `POST /auth/login` requires a bearer
access token:

```
Authorization: Bearer <access_token>
```

Access tokens are short-lived JWTs issued by `POST /auth/login` /
`POST /auth/refresh`. See `docs/security/security-model.md` for the full token-rotation
model.

### Error response shape

Every non-2xx response uses a single, consistent envelope:

```json
{
  "error": {
    "code": "invalid_credentials",
    "message": "Email or password is incorrect."
  }
}
```

`code` is a stable, machine-readable snake_case string (safe to match on in client code);
`message` is a human-readable description (safe to display, but not guaranteed stable
across versions — clients should branch on `code`, not `message`). Common codes used
throughout:

| HTTP status | `code` examples | Meaning |
|---|---|---|
| 400 | `malformed_request` | Request body/query string couldn't be parsed at all (invalid JSON syntax, wrong type for a field, missing a required query param) |
| 401 | `unauthorized` | Missing, invalid, expired, or revoked credentials — deliberately not distinguished further (e.g. "wrong password" vs. "no such user"), to avoid leaking account existence/token state to an attacker |
| 403 | `forbidden` | Authenticated, but not allowed to perform this action |
| 404 | `not_found` | Resource does not exist or caller cannot see it |
| 409 | `conflict` | State conflict (e.g. duplicate username) |
| 413 | `payload_too_large` | Upload/body exceeds configured limit |
| 422 | `validation_error`, or a specific stable code like `already_in_call`/`channel_full` | Well-formed but semantically invalid — either a generic field-level check (`validation_error`) or a named domain rule |
| 429 | `rate_limited` | Rate limit exceeded (see `docs/security/security-model.md`); the response carries a `Retry-After` header, in seconds |
| 500 | `internal_error` | Unexpected server error |

### Pagination

List endpoints that can grow unbounded (notably messages) use **keyset pagination**, never
offset-based pagination or full-history loads (see `docs/database/erd.md` §8). The
convention:

- Request: `?limit=50&before=<cursor>` (cursor is an opaque, base64-encoded
  `(created_at, id)` pair; omit `before` to get the most recent page).
- Response: `{"data": [...], "next_cursor": "<opaque string>" | null}`. `next_cursor` is
  `null` when there is no older page.

### Timestamps and IDs

All timestamps are ISO-8601 / RFC-3339 in UTC (`"2026-03-14T08:21:00Z"`). All resource
IDs are UUIDs (v7) rendered as standard hyphenated strings.

---

## Authentication

### `POST /auth/register`

Create a new user account.

Request:
```json
{
  "username": "ferris",
  "email": "ferris@example.com",
  "password": "correct horse battery staple",
  "display_name": "Ferris"
}
```

Response `201 Created`:
```json
{
  "user": {
    "id": "018f1e3a-7c2e-7b56-8e2a-5a6b6a0a0b11",
    "username": "ferris",
    "email": "ferris@example.com",
    "display_name": "Ferris",
    "created_at": "2026-03-14T08:21:00Z"
  }
}
```

Errors: `409 already_exists` (username/email taken), `400 validation_error` (weak
password, invalid email format), `429 rate_limited` (per-IP).

### `POST /auth/login`

Exchange credentials for an access/refresh token pair.

Request:
```json
{
  "email": "ferris@example.com",
  "password": "correct horse battery staple",
  "device_name": "ferris-laptop"
}
```

Response `200 OK`:
```json
{
  "access_token": "<opaque-access-or-refresh-token>",
  "refresh_token": "<opaque-access-or-refresh-token>",
  "expires_in": 900,
  "user": { "id": "018f1e3a-...", "username": "ferris" },
  "device_id": "018f1e3b-aa11-7c22-9d3e-112233445566"
}
```

`expires_in` is the access token's lifetime in seconds (see
`docs/security/security-model.md` for the locked lifetime values). The refresh token is
intended for storage in the OS keychain via Tauri, never in plain local storage.

Errors: `401 invalid_credentials`, `429 rate_limited` (login attempts are rate-limited
per-account and per-IP).

### `POST /auth/refresh`

Exchange a valid, unexpired, unrevoked refresh token for a new access/refresh token pair
(refresh token rotation — the presented refresh token is invalidated and a new one
issued on every use).

Request:
```json
{ "refresh_token": "<opaque-access-or-refresh-token>" }
```

Response `200 OK`:
```json
{
  "access_token": "<opaque-access-or-refresh-token>",
  "refresh_token": "<opaque-access-or-refresh-token>",
  "expires_in": 900
}
```

Errors: `401 token_expired` / `401 unauthenticated` (token revoked, reused after
rotation, or unknown — see the reuse-detection note in
`docs/security/security-model.md`).

### `POST /auth/logout`

Revoke the current session's refresh token (and, optionally per request body, all
sessions for the account).

Request:
```json
{ "all_devices": false }
```

Response `204 No Content`.

### `GET /auth/me`

Return the authenticated principal's identity and active session summary (distinct from
`GET /users/me`, which returns full profile data) — useful for a cheap "am I still logged
in / who am I" check.

Response `200 OK`:
```json
{
  "user_id": "018f1e3a-7c2e-7b56-8e2a-5a6b6a0a0b11",
  "username": "ferris",
  "session_id": "018f1e3c-...",
  "device_id": "018f1e3b-..."
}
```

---

## Users

### `GET /users/me`

Response `200 OK`:
```json
{
  "id": "018f1e3a-7c2e-7b56-8e2a-5a6b6a0a0b11",
  "username": "ferris",
  "email": "ferris@example.com",
  "display_name": "Ferris",
  "avatar_url": "/avatars/018f1e3a-7c2e-7b56-8e2a-5a6b6a0a0b11.png",
  "bio": "Crab enthusiast.",
  "created_at": "2026-01-02T10:00:00Z"
}
```

`avatar_url` is relative to the API base the client already has configured (this app
never hardcodes a public hostname, `crates/config`'s doc comment) — resolve it against
the same base as every other request, not as a standalone absolute URL. `avatar_url`/
`bio` are `null` until the caller has set them at least once (no `user_profiles` row is
created at registration).

### `PATCH /users/me`

Partial update of the caller's own profile. A field absent from the request body is
left untouched; `bio: ""` clears it.

Request:
```json
{ "display_name": "Ferris the Crab", "bio": "Systems programmer." }
```

Response `200 OK`: updated user object (same shape as `GET /users/me`).

Errors: `422 validation_error` (empty/overlong display name, or an overlong bio).

### `POST /users/me/avatar`

Upload an avatar image. Request: `multipart/form-data` with a single `file` field.
Capped at 5 MiB (`namphar_vc_users::MAX_AVATAR_SIZE_BYTES`), enforced both by a
per-route body limit and again at the application layer. The actual file bytes are
sniffed (magic number, via the `infer` crate) against an image-only allow-list — never
the client-supplied `Content-Type` header or filename extension
(`docs/security/security-model.md` §8). Allowed types: `image/png`, `image/jpeg`,
`image/gif`, `image/webp` — a stricter list than message attachments, since an avatar
isn't a general attachment.

Response `200 OK`: updated user object (same shape as `GET /users/me`), with the new
`avatar_url` set.

Errors: `413 payload_too_large`, `422 validation_error` (unrecognized or disallowed
file type).

### `GET /avatars/{file_name}`

Serves previously-uploaded avatar bytes (the path embedded in `avatar_url`). Any
authenticated user may fetch any (non-deleted) user's avatar — it's a public-facing
profile picture, not conversation-scoped like a message attachment, so there's no
membership check beyond "is logged in". `file_name` is always a server-generated name,
never derived from client input.

Response `200 OK`: the raw image bytes, `Content-Type` set to the sniffed MIME type,
`Content-Disposition: inline`.

Errors: `404 not_found` (no such file).

### `GET /users/{user_id}`

Public profile lookup for another user. Deliberately excludes `email`.

Response `200 OK`:
```json
{
  "id": "018f1e3d-...",
  "username": "gopher",
  "display_name": "Gopher",
  "avatar_url": "/avatars/018f1e3d-....png"
}
```

Errors: `404 not_found` (unknown or soft-deleted user).

### `GET /users/lookup`

Exact username-or-email lookup, scoped to exactly what the "start a new direct
conversation" UI flow needs — same response shape as `GET /users/{user_id}` above. Not
yet implemented: the fuzzy `GET /users/search?q=...&limit=...` endpoint this section
previously described (returning a ranked list of partial matches); only this
exact-match stand-in exists today.

Query:
```
GET /users/lookup?username=ferris
```

Errors: `404 not_found` (no user matches).

---

## Devices

There is no dedicated device-management REST surface (no `GET/POST/DELETE /devices`
today — a prior version of this doc described one, but it was never built). A `devices`
row is still created/updated automatically as a side effect of `POST /auth/login` when
the request includes `device_name` (see Authentication above), purely to label a
session's `user_sessions.device_id` for context; there is no endpoint to list a caller's
devices or to remotely sign out one specific device by id. The closest equivalent today
is `POST /auth/logout` with `all_devices: true`, which revokes every session for the
account rather than targeting a single device.

---

## Conversations

### `GET /conversations`

List conversations the caller is a member of, most recently active first.

Response `200 OK`:
```json
{
  "data": [
    {
      "id": "018f2000-...",
      "kind": "direct",
      "name": null,
      "server_id": null,
      "last_message_at": "2026-03-14T08:19:00Z",
      "unread_count": 3,
      "member_count": 2
    },
    {
      "id": "018f2001-...",
      "kind": "group",
      "name": "project-rusttalk",
      "server_id": "018f1000-...",
      "last_message_at": "2026-03-14T07:55:00Z",
      "unread_count": 0,
      "member_count": 3
    }
  ]
}
```

### `POST /conversations`

Create a direct or group conversation. For `kind: "direct"`, if a direct conversation
already exists between the caller and the given member, the existing conversation is
returned instead of creating a duplicate (see `docs/database/erd.md` §2).

Request:
```json
{ "kind": "direct", "member_ids": ["018f1e3d-..."] }
```

or:

```json
{
  "kind": "group",
  "name": "project-rusttalk",
  "member_ids": ["018f1e3d-...", "018f1e3e-..."],
  "server_id": "018f1000-..."
}
```

Response `201 Created` (or `200 OK` for the direct-conversation dedup case):
```json
{
  "id": "018f2000-...",
  "kind": "direct",
  "name": null,
  "server_id": null,
  "created_at": "2026-03-14T08:00:00Z",
  "member_count": 2
}
```

For a server-scoped group (`server_id` set), the caller must already be a member of
that server (`docs/database/erd.md` §6); otherwise `403 forbidden`.

### `GET /conversations/{conversation_id}`

Response `200 OK`: conversation object as above, including `member_count`.

Errors: `403 forbidden` (caller is not a member), `404 not_found`.

### `GET /conversations/{conversation_id}/members`

Response `200 OK`:
```json
{
  "data": [
    {
      "user_id": "018f1e3a-...",
      "username": "ferris",
      "role": "admin",
      "joined_at": "2026-03-14T08:00:00Z"
    },
    {
      "user_id": "018f1e3d-...",
      "username": "gopher",
      "role": "member",
      "joined_at": "2026-03-14T08:00:00Z"
    }
  ]
}
```

Errors: `403 forbidden` (caller is not a member).

### `POST /conversations/{conversation_id}/members`

Add a member to a group conversation. Only an `'owner'` or `'admin'` member may add
others; direct conversations reject this endpoint entirely (membership is fixed at
creation). Broadcasts `conversation.member_added` to every member, including the one
just added.

Request:
```json
{ "user_id": "018f1e3d-..." }
```

Response `201 Created`:
```json
{
  "user_id": "018f1e3d-...",
  "username": "gopher",
  "role": "member",
  "joined_at": "2026-03-14T08:05:00Z"
}
```

Errors: `403 forbidden` (caller lacks `'owner'`/`'admin'`, or isn't a member at all),
`404 not_found` (conversation or target user doesn't exist), `409 conflict` (target is
already a member), `400 validation_error` (conversation is `kind: "direct"`).

### `DELETE /conversations/{conversation_id}/members/{user_id}`

Remove a member from a group conversation — a member may always remove themselves
(leave); an `'owner'`/`'admin'` may remove anyone except the `'owner'`. Broadcasts
`conversation.member_removed` to every member who was in the conversation before the
removal, including the one removed.

Response `204 No Content`.

Errors: `403 forbidden` (self-removal of the owner aside, caller lacks permission, or
target is the owner), `404 not_found` (conversation or target membership doesn't exist),
`400 validation_error` (conversation is `kind: "direct"`).

---

## Messages

### `GET /conversations/{conversation_id}/messages`

Keyset-paginated message history (see Conventions, and
`docs/database/erd.md` §8 — this endpoint never returns full history in one call).

Query:
```
GET /conversations/{conversation_id}/messages?limit=50&before=eyJjcmVhdGVkX2F0IjoiMjAyNi0wMy0xNFQwODoxOTowMFoiLCJpZCI6IjAxOGYyMDEwIn0
```

Response `200 OK`:
```json
{
  "data": [
    {
      "id": "018f2010-...",
      "conversation_id": "018f2000-...",
      "author_id": "018f1e3a-...",
      "body": "hey, pushed the signaling crate",
      "is_edited": false,
      "attachments": [],
      "reactions": [{ "emoji": "👍", "count": 1, "me": false }],
      "created_at": "2026-03-14T08:19:00Z"
    }
  ],
  "next_cursor": "eyJjcmVhdGVkX2F0IjoiMjAyNi0wMy0xNFQwODoxODowMFoiLCJpZCI6IjAxOGYyMDBmIn0"
}
```

### `POST /conversations/{conversation_id}/messages`

Create a new message. Attachments are a separate step, *after* the message exists
(`message_attachments.message_id` is a `NOT NULL` foreign key — see
`docs/database/erd.md` §2 — so an attachment can only ever reference an
already-created message): post the message body first, then call
`POST /messages/{message_id}/attachments` for each file to attach.

Request:
```json
{ "body": "hey, pushed the signaling crate" }
```

Response `201 Created`: created message object (same shape as in the list above).

Errors: `403 forbidden` (not a member / conversation is read-only for this role),
`422 validation_error` (empty body), `429 rate_limited` (per-account send rate).

### `PATCH /messages/{message_id}`

Edit a message the caller authored.

Request:
```json
{ "body": "hey, pushed the signaling crate (fixed the ICE relay bug)" }
```

Response `200 OK`: updated message object, `is_edited: true`.

Errors: `403 forbidden` (not the author and lacks `messages.edit_any`), `404 not_found`.

### `DELETE /messages/{message_id}`

Soft-delete a message (sets `deleted_at`; clients render a tombstone).

Response `204 No Content`.

Errors: `403 forbidden` (not the author and lacks `messages.delete_any`).

### `POST /messages/{message_id}/reactions`

Add (or, if already present from this user, this is idempotent and a no-op) a reaction.

Request:
```json
{ "emoji": "👍" }
```

Response `201 Created`:
```json
{ "message_id": "018f2010-...", "emoji": "👍", "count": 2 }
```

Errors: `403 forbidden` (not a member), `404 not_found` (message doesn't exist or is
deleted — a deleted message's reactions are hidden, so it can't be reacted to further).

### `DELETE /messages/{message_id}/reactions/{emoji}`

Remove the caller's own reaction (idempotent — a no-op if they hadn't reacted with this
emoji). There is no moderator override here, unlike message edit/delete: a reaction is
purely personal, so only its own author can remove it.

Response `200 OK`:
```json
{ "message_id": "018f2010-...", "emoji": "👍", "count": 1 }
```

Errors: `403 forbidden` (not a member), `404 not_found` (message doesn't exist or is
deleted).

### `POST /messages/{message_id}/attachments`

Upload a file and attach it to an already-existing message the caller authored (no
moderator override — attaching a file is composing one's own message, not a moderation
action, same reasoning as reactions having no moderator override).

Request: `multipart/form-data` with a single `file` field. Capped at 25 MiB
(`namphar_vc_messaging::MAX_ATTACHMENT_SIZE_BYTES`), enforced both by a per-route body
limit and again at the application layer. The actual file bytes are sniffed (magic
number, via the `infer` crate, with a plain-text fallback for files with no binary
signature) against an allow-list — never the client-supplied `Content-Type` header or
filename extension (`docs/security/security-model.md` §8). Allowed types: `image/png`,
`image/jpeg`, `image/gif`, `image/webp`, `audio/mpeg`, `audio/ogg`, `audio/wav`,
`video/mp4`, `video/webm`, `application/pdf`, `text/plain`. At most 10 attachments per
message.

Response `201 Created`:
```json
{
  "id": "018f2020-...",
  "file_name": "diagram.png",
  "content_type": "image/png",
  "size_bytes": 48213
}
```

Broadcasts `message.attachment_added` to every other conversation member (see
`docs/api/websocket-events.md`).

Errors: `403 forbidden` (not the message's author), `404 not_found` (message doesn't
exist or is deleted), `413 payload_too_large`, `422 validation_error` (unrecognized or
disallowed file type, or the message already has the maximum number of attachments).

### `GET /attachments/{attachment_id}`

Download an attachment's bytes. The caller must be a member of the conversation the
owning message belongs to (a tombstoned message's attachments are not downloadable,
same as they're hidden from `MessageDto.attachments`). Served with
`Content-Disposition: inline` for the image types in the allow-list above (so a client
can preview them directly) and `Content-Disposition: attachment` for everything else —
a forced download rather than letting the browser execute a non-media upload as script
(`docs/security/security-model.md` §8's non-executable content-disposition posture).

Response `200 OK`: the raw file bytes, `Content-Type` set to the stored (sniffed) MIME
type.

Errors: `403 forbidden` (not a member), `404 not_found` (attachment, or its owning
message, doesn't exist or is deleted).

### `GET /messages/search`

Full-text search across every message in every conversation the caller is a member of
— the same authorization boundary as `GET /conversations/{conversation_id}/messages`
(`docs/roadmap.md` Phase 5). Uses Postgres `to_tsvector`/`plainto_tsquery` (English
dictionary — stemming, stop-words), not a substring match, so e.g. `"shipped"` matches
a stored `"shipping"`. Ranked by relevance (`ts_rank`), newest first as a tiebreaker. A
tombstoned message's cleared body never matches. Unlike history, this is a flat
capped list (relevance order doesn't page the way keyset history does), not
keyset-paginated.

Query:
```
GET /messages/search?q=release%20notes&limit=20
```

`limit` is clamped the same way as history's `limit` (default 50, max 200). An empty or
whitespace-only `q` returns an empty result rather than an error.

Response `200 OK`: same `{ "data": [...] }` shape as the history endpoint above, one
entry per matching message across (potentially) many different conversations — each
entry's own `conversation_id` says which.

Errors: none beyond the usual `401 unauthorized` for a missing/invalid token — an
unmatched or empty query is a normal empty result, not an error.

---

## Notifications

The `notifications`/`notification_preferences` domain (`docs/database/erd.md` §4,
`docs/roadmap.md` Phase 5). Distinct from `GET /settings`'s
`notification_prefs`/`notification_preferences` bag above — this is the stable,
structured set the backend actually queries to decide whether to create a
notification; `GET /settings`'s copy is a client-convenience preferences store and
isn't wired to anything yet.

A notification is currently created for three kinds of event, each gated by its own
preference toggle:

| `kind`           | Created when…                                              | Gated by                     |
| ---------------- | ----------------------------------------------------------- | ----------------------------- |
| `mention`        | a message contains `@username` for a conversation member    | `mentions_enabled`             |
| `direct_message` | a message is sent in a `"direct"` conversation               | `direct_messages_enabled`      |
| `call_missed`    | a 1:1 call ends while still `ringing` (never accepted)        | `calls_enabled`                |

At most one notification is created per recipient per message — a mentioned
recipient gets `mention`, never also `direct_message` for the same message. A missed
call notifies the callee (not whoever ended the call), unless the callee is the one
who ended it themselves. `kind` has no CHECK constraint in the schema; the set above
is an application-level contract, not an enforced one.

### `GET /notifications`

Keyset-paginated, newest-first notification history for the caller — same
`before`/`limit`/`next_cursor` shape as `GET /conversations/{id}/messages`.

Query:
```
GET /notifications?limit=50&before=<cursor>
```

Response `200 OK`:
```json
{
  "data": [
    {
      "id": "...",
      "kind": "mention",
      "payload": { "actor_id": "...", "conversation_id": "...", "message_id": "..." },
      "read_at": null,
      "created_at": "2026-01-01T00:00:00Z"
    }
  ],
  "next_cursor": null
}
```

`payload` shape depends on `kind`: `mention`/`direct_message` carry `actor_id`,
`conversation_id`, `message_id`; `call_missed` carries `actor_id`, `call_id`.

### `GET /notifications/unread-count`

Response `200 OK`:
```json
{ "unread_count": 3 }
```

### `POST /notifications/{notification_id}/read`

Marks one notification read. Idempotent-safe: marking an already-read notification is
a no-op, not an error. A notification that doesn't exist or isn't the caller's returns
`404 not_found` (not `403 forbidden` — existence isn't distinguishable from "not
yours" without leaking it).

Response `200 OK`: the updated notification (same shape as a `GET /notifications`
entry).

### `POST /notifications/read-all`

Marks every one of the caller's unread notifications read.

Response `204 No Content`.

### `GET /notifications/preferences`

Response `200 OK`:
```json
{
  "mentions_enabled": true,
  "direct_messages_enabled": true,
  "calls_enabled": true
}
```

No row is created at registration — a user with no `notification_preferences` row
gets this default (all enabled), not a `404`.

### `PATCH /notifications/preferences`

Partial update; an omitted field keeps its current (or default) value.

Request:
```json
{ "direct_messages_enabled": false }
```

Response `200 OK`: full updated preferences (same shape as the `GET` above).

---

## Voice

### `POST /voice/calls`

Place a 1:1 call.

Request:
```json
{ "callee_id": "018f1e3d-..." }
```

Response `201 Created`:
```json
{
  "id": "018f3000-...",
  "caller_id": "018f1e3a-...",
  "callee_id": "018f1e3d-...",
  "status": "ringing",
  "created_at": "2026-03-14T08:25:00Z"
}
```

Errors: `422 unprocessable_entity` (`code: "already_in_call"` if either party is already
on an active call), `429 rate_limited` (per-account call-initiation rate).

### `POST /voice/calls/{call_id}/accept`

Response `200 OK`: call object with `status: "accepted"`, `accepted_at` set. Triggers
`call.accepted` to the caller over WebSocket (see
`docs/api/websocket-events.md`).

### `POST /voice/calls/{call_id}/reject`

Response `200 OK`: call object with `status: "rejected"`.

### `POST /voice/calls/{call_id}/end`

Response `200 OK`: call object with `status: "ended"`, `ended_at` set. Valid from either
party, at any point after `accepted` (or to cancel a still-`ringing` call).

### `GET /servers`

Lists every server the caller belongs to (oldest first) — the server list the channel
sidebar is built from. There is no broader server directory/search endpoint: Phase 4 has
no discovery system, so this only ever returns servers the caller has already created or
joined.

Response `200 OK`:
```json
{
  "data": [
    { "id": "018f1000-...", "name": "Namphar VC Community", "owner_id": "018f1e3a-...", "icon_url": null, "created_at": "2026-03-14T08:00:00Z" }
  ]
}
```

### `POST /servers`

Creates a server. The caller becomes both its owner (`servers.owner_id`) and first
member — there is no separate "create then invite yourself" step.

Request:
```json
{ "name": "Namphar VC Community" }
```

Response `201 Created`:
```json
{
  "id": "018f1000-...",
  "name": "Namphar VC Community",
  "owner_id": "018f1e3a-...",
  "icon_url": null,
  "created_at": "2026-03-14T08:00:00Z"
}
```

### `POST /servers/{server_id}/join`

Joins an existing server. **Phase 4 deliberately has no invite/discovery system** — any
authenticated user who already knows a `server_id` may join it; a real invite flow
(invite links, approval, discoverable/public server directories) is out of scope for this
phase and may be added later without changing this endpoint's shape. Idempotent: joining
a server you already belong to is a no-op.

Response `204 No Content`.

Errors: `404 not_found` (no such server).

### `POST /servers/{server_id}/channels`

Create a persistent voice channel in a server's channel list. Owner-only
(`servers.owner_id`) for Phase 4; see `docs/architecture/voice-architecture.md` §2.1 and
`docs/roadmap.md` Phase 4 for why this replaced the earlier ad-hoc `POST /voice/rooms`
design — a channel is **never** auto-deleted when it empties out, unlike that earlier
design.

Request:
```json
{ "name": "standup" }
```

Response `201 Created`:
```json
{
  "id": "018f4000-...",
  "name": "standup",
  "server_id": "018f1000-...",
  "max_participants": 20,
  "member_count": 0,
  "created_at": "2026-03-14T08:30:00Z"
}
```

Errors: `403 forbidden` (caller is not the server owner).

### `DELETE /voice/channels/{channel_id}`

Owner-only. Force-closes any active LiveKit session for the channel and removes it from
every member's channel list (`closed_at` is set — see `docs/database/erd.md` §3/§7).

Response `204 No Content`.

### `POST /voice/channels/{channel_id}/join`

Registers channel membership server-side (distinct from, and a prerequisite to, calling
`POST /voice/channels/{channel_id}/token` to actually obtain SFU credentials — this
endpoint is what enforces the 20-participant cap and emits
`voice.channel.member_joined` to every member of the owning server, not just the
channel's other occupants).

Response `200 OK`:
```json
{ "channel_id": "018f4000-...", "user_id": "018f1e3a-...", "joined_at": "2026-03-14T08:31:00Z" }
```

Errors: `403 forbidden` (not a member of the owning server), `422 unprocessable_entity`
(`code: "channel_full"`).

### `POST /voice/channels/{channel_id}/leave`

Response `204 No Content`. The `voice_channels` row itself is unaffected — it remains
listed at a lower `member_count`, even if that reaches zero.

### `GET /servers/{server_id}` — includes the channel list

Response `200 OK` (abbreviated to the voice-relevant fields):
```json
{
  "id": "018f1000-...",
  "name": "Namphar VC Community",
  "channels": [
    {
      "id": "018f4000-...",
      "name": "standup",
      "max_participants": 20,
      "member_count": 2,
      "members": [
        { "user_id": "018f1e3a-...", "is_muted": false, "is_speaking": true }
      ]
    },
    { "id": "018f4001-...", "name": "general", "max_participants": 20, "member_count": 0, "members": [] }
  ]
}
```

This is how the channel-list UI shows live presence for channels a member has **not**
joined — the member list is included for every channel, not only the one the caller is
currently in.

### `POST /voice/channels/{channel_id}/token`

Mint a short-lived LiveKit access token for the caller to join this channel's SFU session
(see `docs/architecture/voice-architecture.md` §2.4). Requires the caller to already have
an active `voice_channel_members` row (i.e. to have called `join` first), or performs the
join implicitly if the channel is not full — exact behavior is an implementation choice
documented at the handler level, but the **server-side authorization check always
happens before a token is minted.**

Response `200 OK`:
```json
{
  "token": "eyJhbGciOiJIUzI1NiJ9....(LiveKit JWT)....",
  "livekit_ws_url": "wss://chat.example.com/livekit",
  "expires_in": 60
}
```

Errors: `403 forbidden`, `422 unprocessable_entity` (`code: "channel_full"`),
`429 rate_limited` (per-account token-mint rate).

### `POST /voice/channels/{channel_id}/kick`

Owner-only. Forcibly removes a participant from the channel's live LiveKit session (via
the `SfuAdapter`'s `remove_participant`, `docs/architecture/voice-architecture.md` §2.7)
and clears their `voice_channel_members` row; the channel itself remains listed and
joinable afterward, and the kicked participant may rejoin later unless re-kicked. Added
alongside the implementation — not present when this doc's Voice section was first
written — since `docs/roadmap.md` Phase 4's acceptance criteria explicitly requires
owner-kick.

Request:
```json
{ "user_id": "018f1e3d-..." }
```

Response `204 No Content`. Triggers `voice.channel.member_left` to every member of the
owning server, same as a voluntary leave.

Errors: `403 forbidden` (caller is not the server owner).

---

## Settings

### `GET /settings`

Response `200 OK`:
```json
{
  "theme": "dark",
  "notification_prefs": { "sound_enabled": true },
  "notification_preferences": {
    "mentions_enabled": true,
    "direct_messages_enabled": true,
    "calls_enabled": true,
    "delivery_mode": "all"
  }
}
```

### `PATCH /settings`

Partial update.

Request:
```json
{ "theme": "light" }
```

Response `200 OK`: full updated settings object (same shape as `GET /settings`).

Errors: `400 validation_error` (unknown `theme` value).
