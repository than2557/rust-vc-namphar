import { create } from "zustand";
import * as api from "../services/api";
import { RealtimeClient } from "../services/realtime";
import type { ConversationDto, MessageDto, WsEnvelope } from "../types/messaging";

interface MessageCreatedPayload {
  id: string;
  author_id: string | null;
  body: string | null;
  is_edited: boolean;
  created_at: string;
}

interface TypingPayload {
  is_typing: boolean;
}

interface ChatState {
  conversations: ConversationDto[];
  activeConversationId: string | null;
  messagesByConversation: Record<string, MessageDto[]>;
  nextCursorByConversation: Record<string, string | null>;
  typingByConversation: Record<string, boolean>;
  loading: boolean;
  error: string | null;
  realtime: RealtimeClient | null;
  accessToken: string | null;

  connectRealtime: (accessToken: string) => void;
  disconnectRealtime: () => void;
  loadConversations: (accessToken: string) => Promise<void>;
  openConversation: (accessToken: string, conversationId: string) => Promise<void>;
  loadOlderMessages: (accessToken: string, conversationId: string) => Promise<void>;
  sendMessage: (accessToken: string, conversationId: string, body: string) => Promise<void>;
  startDirectConversation: (accessToken: string, username: string) => Promise<ConversationDto>;
  sendTyping: (conversationId: string, isTyping: boolean) => void;
  markRead: (conversationId: string, messageId: string) => void;
}

export const useChatStore = create<ChatState>((set, get) => ({
  conversations: [],
  activeConversationId: null,
  messagesByConversation: {},
  nextCursorByConversation: {},
  typingByConversation: {},
  loading: false,
  error: null,
  realtime: null,
  accessToken: null,

  connectRealtime: (accessToken) => {
    get().realtime?.disconnect();
    const client = new RealtimeClient(accessToken);
    client.onEvent((envelope) => handleIncomingEnvelope(set, get, envelope));
    client.connect();
    set({ realtime: client, accessToken });
  },

  disconnectRealtime: () => {
    get().realtime?.disconnect();
    set({ realtime: null, accessToken: null });
  },

  loadConversations: async (accessToken) => {
    set({ loading: true, error: null });
    try {
      const response = await api.listConversations(accessToken);
      set({ conversations: response.data, loading: false });
    } catch (err) {
      set({
        error: err instanceof Error ? err.message : "Failed to load conversations",
        loading: false,
      });
    }
  },

  openConversation: async (accessToken, conversationId) => {
    set({ activeConversationId: conversationId });
    set((state) => ({
      conversations: state.conversations.map((c) =>
        c.id === conversationId ? { ...c, unread_count: 0 } : c,
      ),
    }));

    if (get().messagesByConversation[conversationId]) {
      return;
    }
    const page = await api.listMessages(accessToken, conversationId, { limit: 50 });
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: [...page.data].reverse(),
      },
      nextCursorByConversation: {
        ...state.nextCursorByConversation,
        [conversationId]: page.next_cursor,
      },
    }));
  },

  loadOlderMessages: async (accessToken, conversationId) => {
    const cursor = get().nextCursorByConversation[conversationId];
    if (!cursor) {
      return;
    }
    const page = await api.listMessages(accessToken, conversationId, { limit: 50, before: cursor });
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: [...page.data].reverse().concat(state.messagesByConversation[conversationId] ?? []),
      },
      nextCursorByConversation: {
        ...state.nextCursorByConversation,
        [conversationId]: page.next_cursor,
      },
    }));
  },

  sendMessage: async (accessToken, conversationId, body) => {
    const message = await api.sendMessage(accessToken, conversationId, body);
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: [...(state.messagesByConversation[conversationId] ?? []), message],
      },
      conversations: state.conversations.map((c) =>
        c.id === conversationId ? { ...c, last_message_at: message.created_at } : c,
      ),
    }));
  },

  startDirectConversation: async (accessToken, username) => {
    const otherUser = await api.lookupUser(accessToken, username);
    const conversation = await api.createDirectConversation(accessToken, otherUser.id);
    set((state) => ({
      conversations: state.conversations.some((c) => c.id === conversation.id)
        ? state.conversations
        : [conversation, ...state.conversations],
    }));
    return conversation;
  },

  sendTyping: (conversationId, isTyping) => {
    get().realtime?.send({
      event_type: "message.typing",
      conversation_id: conversationId,
      payload: { is_typing: isTyping },
    });
  },

  markRead: (conversationId, messageId) => {
    get().realtime?.send({
      event_type: "message.read",
      conversation_id: conversationId,
      payload: { message_id: messageId },
    });
  },
}));

function handleIncomingEnvelope(
  set: (fn: (state: ChatState) => Partial<ChatState>) => void,
  get: () => ChatState,
  envelope: WsEnvelope,
): void {
  switch (envelope.event_type) {
    case "message.created": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as MessageCreatedPayload;
      const message: MessageDto = {
        id: payload.id,
        conversation_id: conversationId,
        sender_id: payload.author_id,
        body: payload.body,
        is_edited: payload.is_edited,
        created_at: payload.created_at,
      };
      let isNewConversation = false;
      set((state) => {
        const existing = state.messagesByConversation[conversationId] ?? [];
        if (existing.some((m) => m.id === message.id)) {
          return {};
        }
        const isActive = state.activeConversationId === conversationId;
        isNewConversation = !state.conversations.some((c) => c.id === conversationId);
        return {
          messagesByConversation: {
            ...state.messagesByConversation,
            [conversationId]: [...existing, message],
          },
          conversations: state.conversations.map((c) =>
            c.id === conversationId
              ? {
                  ...c,
                  last_message_at: message.created_at,
                  unread_count: isActive ? 0 : c.unread_count + 1,
                }
              : c,
          ),
        };
      });
      // A message for a conversation we don't have yet (e.g. someone just
      // started a first-time DM with us) — pull the conversation list so it
      // shows up in the sidebar instead of staying invisible.
      if (isNewConversation) {
        const token = get().accessToken;
        if (token) {
          void api.listConversations(token).then((response) => {
            set(() => ({ conversations: response.data }));
          });
        }
      }
      break;
    }
    case "message.typing": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as TypingPayload;
      set((state) => ({
        typingByConversation: { ...state.typingByConversation, [conversationId]: payload.is_typing },
      }));
      if (payload.is_typing) {
        setTimeout(() => {
          set((state) => ({
            typingByConversation: { ...state.typingByConversation, [conversationId]: false },
          }));
        }, 4000);
      }
      break;
    }
    default:
      break;
  }
}
