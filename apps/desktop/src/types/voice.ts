// Mirrors crates/protocol/src/rest/voice.rs and docs/api/websocket-events.md §4.4/4.5.

export type CallStatus = "ringing" | "accepted" | "rejected" | "ended" | "missed";

export interface CallDto {
  id: string;
  caller_id: string;
  callee_id: string;
  status: CallStatus;
  accepted_at: string | null;
  ended_at: string | null;
  created_at: string;
}

export interface IceServerDto {
  urls: string[];
  username?: string;
  credential?: string;
}

export interface IceServersResponse {
  ice_servers: IceServerDto[];
  ttl_seconds: number;
}

export interface CallIncomingPayload {
  call_id: string;
  caller_id: string;
}

export interface CallLifecyclePayload {
  call_id: string;
}

export interface CallEndedPayload {
  call_id: string;
  reason: string;
}

export interface WebrtcOfferPayload {
  sdp: string;
}

export interface WebrtcAnswerPayload {
  sdp: string;
}

export interface WebrtcIceCandidatePayload {
  candidate: string;
  sdp_mid: string | null;
  sdp_m_line_index: number | null;
}

// --- Phase 4: servers + persistent voice channels (crates/protocol/src/rest/voice.rs) ---

export interface ServerDto {
  id: string;
  name: string;
  owner_id: string | null;
  icon_url: string | null;
  created_at: string;
}

export interface VoiceChannelMemberDto {
  user_id: string;
  is_muted: boolean;
  is_speaking: boolean;
}

export interface VoiceChannelDto {
  id: string;
  name: string;
  max_participants: number;
  member_count: number;
  members: VoiceChannelMemberDto[];
}

export interface ServerWithChannelsDto {
  id: string;
  name: string;
  owner_id: string | null;
  icon_url: string | null;
  created_at: string;
  channels: VoiceChannelDto[];
}

export interface ChannelCreatedDto {
  id: string;
  name: string;
  server_id: string;
  max_participants: number;
  member_count: number;
  created_at: string;
}

export interface JoinChannelResponse {
  channel_id: string;
  user_id: string;
  joined_at: string;
}

export interface ChannelTokenResponse {
  token: string;
  livekit_ws_url: string;
  expires_in: number;
}

// --- WS payloads: docs/api/websocket-events.md §4.6 ---

export interface VoiceChannelCreatedPayload {
  name: string;
  server_id: string;
  max_participants: number;
}

export interface VoiceChannelDeletedPayload {
  server_id: string;
}

export interface ServerDeletedPayload {
  server_id: string;
}

export interface VoiceChannelMemberJoinedOrLeftPayload {
  user_id: string;
  member_count: number;
}

export interface VoiceChannelMemberUpdatedPayload {
  user_id: string;
  is_muted: boolean;
  is_speaking: boolean;
}
