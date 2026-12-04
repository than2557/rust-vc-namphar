import { create } from "zustand";
import * as api from "../services/api";
import { WebrtcCallClient } from "../services/webrtcClient";
import { useChatStore } from "./chatStore";
import type {
  CallDto,
  CallEndedPayload,
  CallIncomingPayload,
  CallLifecyclePayload,
  WebrtcAnswerPayload,
  WebrtcIceCandidatePayload,
  WebrtcOfferPayload,
} from "../types/voice";
import type { WsEnvelope } from "../types/messaging";

export type CallPhase = "idle" | "outgoing" | "incoming" | "active";

interface CallPeer {
  id: string;
  displayName: string;
}

interface CallState {
  phase: CallPhase;
  call: CallDto | null;
  peer: CallPeer | null;
  isMuted: boolean;
  connectionState: RTCPeerConnectionState | null;
  remoteStream: MediaStream | null;
  error: string | null;
  lastEndReason: string | null;

  client: WebrtcCallClient | null;
  pendingOffer: WebrtcOfferPayload | null;

  startCall: (accessToken: string, calleeId: string, calleeDisplayName: string) => Promise<void>;
  acceptIncoming: (accessToken: string) => Promise<void>;
  rejectIncoming: (accessToken: string) => Promise<void>;
  hangUp: (accessToken: string) => Promise<void>;
  toggleMute: () => void;
  handleEnvelope: (envelope: WsEnvelope) => void;
  reset: (lastEndReason?: string | null) => void;
}

function resolveDisplayName(userId: string): string {
  const match = useChatStore
    .getState()
    .conversations.find((c) => c.other_user?.id === userId);
  return match?.other_user?.display_name ?? "Unknown caller";
}

async function setUpClient(
  accessToken: string,
  set: (fn: (state: CallState) => Partial<CallState>) => void,
): Promise<WebrtcCallClient> {
  const { ice_servers } = await api.getIceServers(accessToken);
  const client = new WebrtcCallClient(ice_servers);

  client.onConnectionStateChange = (state) => set(() => ({ connectionState: state }));
  client.onRemoteStream = (stream) => set(() => ({ remoteStream: stream }));
  client.onIceCandidate = (candidate) => {
    const callId = useCallStore.getState().call?.id;
    if (!callId) return;
    useChatStore.getState().realtime?.send({
      event_type: "webrtc.ice_candidate",
      room_id: callId,
      payload: {
        candidate: candidate.candidate ?? "",
        sdp_mid: candidate.sdpMid ?? null,
        sdp_m_line_index: candidate.sdpMLineIndex ?? null,
      },
    });
  };

  await client.start();
  return client;
}

export const useCallStore = create<CallState>((set, get) => ({
  phase: "idle",
  call: null,
  peer: null,
  isMuted: false,
  connectionState: null,
  remoteStream: null,
  error: null,
  lastEndReason: null,
  client: null,
  pendingOffer: null,

  startCall: async (accessToken, calleeId, calleeDisplayName) => {
    set(() => ({
      phase: "outgoing",
      peer: { id: calleeId, displayName: calleeDisplayName },
      error: null,
      lastEndReason: null,
    }));
    try {
      const call = await api.placeCall(accessToken, calleeId);
      const client = await setUpClient(accessToken, set);
      set(() => ({ call, client }));
    } catch (err) {
      set(() => ({
        phase: "idle",
        error: err instanceof Error ? err.message : "Could not place call",
      }));
    }
  },

  acceptIncoming: async (accessToken) => {
    const current = get().call;
    if (!current) return;
    try {
      const call = await api.acceptCall(accessToken, current.id);
      const client = await setUpClient(accessToken, set);
      set(() => ({ call, client, phase: "active" }));

      const pending = get().pendingOffer;
      if (pending) {
        const answer = await client.createAnswer({ type: "offer", sdp: pending.sdp });
        useChatStore.getState().realtime?.send({
          event_type: "webrtc.answer",
          room_id: call.id,
          payload: { sdp: answer.sdp },
        });
        set(() => ({ pendingOffer: null }));
      }
    } catch (err) {
      set(() => ({ error: err instanceof Error ? err.message : "Could not accept call" }));
    }
  },

  rejectIncoming: async (accessToken) => {
    const current = get().call;
    if (!current) {
      get().reset();
      return;
    }
    try {
      await api.rejectCall(accessToken, current.id);
    } catch {
      // best-effort: fall through to local reset regardless
    }
    get().reset();
  },

  hangUp: async (accessToken) => {
    const current = get().call;
    get().client?.close();
    if (current) {
      try {
        await api.endCall(accessToken, current.id);
      } catch {
        // best-effort: the other party or the server may have already ended it
      }
    }
    get().reset();
  },

  toggleMute: () => {
    const muted = !get().isMuted;
    get().client?.setMuted(muted);
    set(() => ({ isMuted: muted }));
  },

  handleEnvelope: (envelope) => {
    switch (envelope.event_type) {
      case "call.incoming": {
        if (get().phase !== "idle") return; // already busy locally
        const payload = envelope.payload as CallIncomingPayload;
        set(() => ({
          phase: "incoming",
          peer: { id: payload.caller_id, displayName: resolveDisplayName(payload.caller_id) },
          call: {
            id: payload.call_id,
            caller_id: payload.caller_id,
            callee_id: "",
            status: "ringing",
            accepted_at: null,
            ended_at: null,
            created_at: new Date().toISOString(),
          },
          error: null,
          lastEndReason: null,
        }));
        break;
      }
      case "call.accepted": {
        const payload = envelope.payload as CallLifecyclePayload;
        const state = get();
        if (state.phase !== "outgoing" || state.call?.id !== payload.call_id || !state.client) {
          return;
        }
        set(() => ({ phase: "active" }));
        void state.client.createOffer().then((offer) => {
          useChatStore.getState().realtime?.send({
            event_type: "webrtc.offer",
            room_id: payload.call_id,
            payload: { sdp: offer.sdp },
          });
        });
        break;
      }
      case "call.rejected": {
        const payload = envelope.payload as CallLifecyclePayload;
        if (get().call?.id !== payload.call_id) return;
        get().client?.close();
        get().reset("rejected");
        break;
      }
      case "call.ended": {
        const payload = envelope.payload as CallEndedPayload;
        if (get().call?.id !== payload.call_id) return;
        get().client?.close();
        get().reset(payload.reason);
        break;
      }
      case "webrtc.offer": {
        const payload = envelope.payload as WebrtcOfferPayload;
        const state = get();
        if (state.call?.id !== envelope.room_id) return;
        if (!state.client) {
          set(() => ({ pendingOffer: payload }));
          return;
        }
        void state.client.createAnswer({ type: "offer", sdp: payload.sdp }).then((answer) => {
          useChatStore.getState().realtime?.send({
            event_type: "webrtc.answer",
            room_id: envelope.room_id,
            payload: { sdp: answer.sdp },
          });
        });
        break;
      }
      case "webrtc.answer": {
        const payload = envelope.payload as WebrtcAnswerPayload;
        const state = get();
        if (state.call?.id !== envelope.room_id || !state.client) return;
        void state.client.acceptAnswer({ type: "answer", sdp: payload.sdp });
        break;
      }
      case "webrtc.ice_candidate": {
        const payload = envelope.payload as WebrtcIceCandidatePayload;
        const state = get();
        if (state.call?.id !== envelope.room_id || !state.client) return;
        void state.client.addIceCandidate({
          candidate: payload.candidate,
          sdpMid: payload.sdp_mid ?? undefined,
          sdpMLineIndex: payload.sdp_m_line_index ?? undefined,
        });
        break;
      }
      default:
        break;
    }
  },

  reset: (lastEndReason = null) => {
    set(() => ({
      phase: "idle",
      call: null,
      peer: null,
      isMuted: false,
      connectionState: null,
      remoteStream: null,
      client: null,
      pendingOffer: null,
      lastEndReason,
    }));
  },
}));
