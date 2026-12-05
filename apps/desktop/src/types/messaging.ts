// Mirrors crates/protocol/src/rest/{conversation,message}.rs and
// crates/protocol/src/ws.rs.

export interface ConversationMemberDto {
  id: string;
  username: string;
  display_name: string;
}

export interface ConversationDto {
  id: string;
  kind: string;
  name: string | null;
  server_id: string | null;
  created_at: string;
  last_message_at: string | null;
  unread_count: number;
  member_count: number;
  other_user: ConversationMemberDto | null;
}

export interface ConversationMembershipDto {
  user_id: string;
  username: string;
  role: string;
  joined_at: string;
}

export interface ReactionDto {
  emoji: string;
  count: number;
  me: boolean;
}

export interface AttachmentDto {
  id: string;
  file_name: string;
  content_type: string;
  size_bytes: number;
}

export interface MessageDto {
  id: string;
  conversation_id: string;
  sender_id: string | null;
  body: string | null;
  is_edited: boolean;
  is_deleted: boolean;
  reactions: ReactionDto[];
  attachments: AttachmentDto[];
  created_at: string;
}

export interface ReactionCountDto {
  message_id: string;
  emoji: string;
  count: number;
}

export interface PublicUserDto {
  id: string;
  username: string;
  display_name: string;
}

export interface DataResponse<T> {
  data: T[];
}

export interface PagedResponse<T> {
  data: T[];
  next_cursor: string | null;
}

/// The WebSocket envelope every frame (in both directions) is wrapped in —
/// see docs/api/websocket-events.md §2.
export interface WsEnvelope<T = unknown> {
  event_id: string;
  event_type: string;
  sender_id: string | null;
  timestamp: string;
  conversation_id?: string;
  room_id?: string;
  payload: T;
}
