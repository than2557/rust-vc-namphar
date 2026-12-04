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
