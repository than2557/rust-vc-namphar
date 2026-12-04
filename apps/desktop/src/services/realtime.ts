// Thin client for the `/ws` gateway (docs/api/websocket-events.md). Handles
// authentication, the connection.established handshake, reconnect-with-
// resume_cursor catch-up, and a simple pub/sub surface for the chat store.

import type { WsEnvelope } from "../types/messaging";
import { getApiBaseUrl } from "./serverConfig";

type Listener = (envelope: WsEnvelope) => void;

const RECONNECT_DELAY_MS = 2000;

function websocketUrl(): string {
  const apiBase = new URL(getApiBaseUrl());
  const wsProtocol = apiBase.protocol === "https:" ? "wss:" : "ws:";
  return `${wsProtocol}//${apiBase.host}/ws`;
}

export class RealtimeClient {
  private socket: WebSocket | null = null;
  private listeners = new Set<Listener>();
  private resumeCursor: string | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private closedByCaller = false;
  private accessToken: string;

  constructor(accessToken: string) {
    this.accessToken = accessToken;
  }

  updateAccessToken(accessToken: string): void {
    this.accessToken = accessToken;
  }

  connect(): void {
    this.closedByCaller = false;
    const params = new URLSearchParams({ token: this.accessToken });
    if (this.resumeCursor) {
      params.set("resume_cursor", this.resumeCursor);
    }

    const socket = new WebSocket(`${websocketUrl()}?${params.toString()}`);
    this.socket = socket;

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
      if (!this.closedByCaller) {
        this.reconnectTimer = setTimeout(() => this.connect(), RECONNECT_DELAY_MS);
      }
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
