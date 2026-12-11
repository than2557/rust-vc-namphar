// Thin client for the `/ws` gateway (docs/api/websocket-events.md). Handles
// authentication, the connection.established handshake, reconnect-with-
// resume_cursor catch-up, and a simple pub/sub surface for the chat store.

import type { WsEnvelope } from "../types/messaging";
import { getApiBaseUrl } from "./serverConfig";

type Listener = (envelope: WsEnvelope) => void;

// Exposed so the UI can show a clear "reconnecting"/"offline" state
// (docs/roadmap.md Phase 6's network-failure testing) instead of a silent
// gap in live updates during a backend restart or network blip —
// "connecting" covers both the first attempt and every retry.
export type ConnectionStatus = "connecting" | "open" | "closed";
type StatusListener = (status: ConnectionStatus) => void;

const RECONNECT_BASE_DELAY_MS = 1000;
const RECONNECT_MAX_DELAY_MS = 30000;

function websocketUrl(): string {
  const apiBase = new URL(getApiBaseUrl());
  const wsProtocol = apiBase.protocol === "https:" ? "wss:" : "ws:";
  return `${wsProtocol}//${apiBase.host}/ws`;
}

export class RealtimeClient {
  private socket: WebSocket | null = null;
  private listeners = new Set<Listener>();
  private statusListeners = new Set<StatusListener>();
  private status: ConnectionStatus = "closed";
  private resumeCursor: string | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private closedByCaller = false;
  private reconnectAttempt = 0;
  private accessToken: string;

  constructor(accessToken: string) {
    this.accessToken = accessToken;
  }

  updateAccessToken(accessToken: string): void {
    this.accessToken = accessToken;
  }

  getStatus(): ConnectionStatus {
    return this.status;
  }

  onStatusChange(listener: StatusListener): () => void {
    this.statusListeners.add(listener);
    return () => this.statusListeners.delete(listener);
  }

  private setStatus(status: ConnectionStatus): void {
    if (this.status === status) return;
    this.status = status;
    for (const listener of this.statusListeners) {
      listener(status);
    }
  }

  connect(): void {
    this.closedByCaller = false;
    this.setStatus("connecting");
    const params = new URLSearchParams({ token: this.accessToken });
    if (this.resumeCursor) {
      params.set("resume_cursor", this.resumeCursor);
    }

    const socket = new WebSocket(`${websocketUrl()}?${params.toString()}`);
    this.socket = socket;

    socket.addEventListener("open", () => {
      this.reconnectAttempt = 0;
      this.setStatus("open");
    });

    socket.addEventListener("message", (event) => {
      let envelope: WsEnvelope;
      try {
        envelope = JSON.parse(event.data as string) as WsEnvelope;
      } catch {
        return;
      }

      if (envelope.event_type === "connection.established") {
        const payload = envelope.payload as { resume_cursor?: string };
        if (payload.resume_cursor) {
          this.resumeCursor = payload.resume_cursor;
        }
      }

      for (const listener of this.listeners) {
        listener(envelope);
      }
    });

    socket.addEventListener("close", () => {
      if (this.closedByCaller) {
        this.setStatus("closed");
        return;
      }
      // Keep showing "connecting" (surfaced by the UI as "reconnecting")
      // through every retry rather than dropping to a bare "closed" between
      // attempts, so a sustained outage reads as one continuous state.
      this.setStatus("connecting");
      const delay = Math.min(
        RECONNECT_BASE_DELAY_MS * 2 ** this.reconnectAttempt,
        RECONNECT_MAX_DELAY_MS,
      );
      this.reconnectAttempt += 1;
      this.reconnectTimer = setTimeout(() => this.connect(), delay);
    });
  }

  send(frame: {
    event_type: string;
    conversation_id?: string;
    room_id?: string;
    payload: unknown;
  }): void {
    if (this.socket?.readyState !== WebSocket.OPEN) {
      return;
    }
    const envelope: WsEnvelope = {
      event_id: crypto.randomUUID(),
      event_type: frame.event_type,
      sender_id: null,
      timestamp: new Date().toISOString(),
      conversation_id: frame.conversation_id,
      room_id: frame.room_id,
      payload: frame.payload,
    };
    this.socket.send(JSON.stringify(envelope));
  }

  onEvent(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  disconnect(): void {
    this.closedByCaller = true;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.socket?.close();
    this.socket = null;
  }
}
