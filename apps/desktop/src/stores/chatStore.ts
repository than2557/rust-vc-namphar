import { create } from "zustand";
import * as api from "../services/api";
import { RealtimeClient, type ConnectionStatus } from "../services/realtime";
import { useAuthStore } from "./authStore";
import type {
  AttachmentDto,
  ConversationDto,
  ConversationMembershipDto,
  MessageDto,
  NotificationDto,
  NotificationPreferencesDto,
  WsEnvelope,
} from "../types/messaging";

interface MessageCreatedPayload {
  id: string;
  author_id: string | null;
  body: string | null;
  is_edited: boolean;
  created_at: string;
}

interface MessageUpdatedPayload {
  id: string;
  body: string | null;
  is_edited: boolean;
}

interface MessageDeletedPayload {
  id: string;
}

interface ReactionChangedPayload {
  message_id: string;
  emoji: string;
  count: number;
  user_id: string;
}

interface AttachmentAddedPayload {
  message_id: string;
  attachment: AttachmentDto;
}

interface TypingPayload {
  is_typing: boolean;
}

interface MemberAddedPayload {
  user_id: string;
  username: string;
  role: string;
  joined_at: string;
  member_count: number;
}

interface MemberRemovedPayload {
  user_id: string;
  member_count: number;
}

interface NotificationCreatedPayload {
  id: string;
  kind: string;
  payload: Record<string, unknown>;
  created_at: string;
}

// A fresh `[]` literal as a selector fallback is a new reference on every
// render, which breaks `useSyncExternalStore`'s change-detection (see the
// same fix in ChannelSidebar.tsx) — share one stable empty array instead.
const EMPTY_MEMBERS: ConversationMembershipDto[] = [];

interface ChatState {
  conversations: ConversationDto[];
  activeConversationId: string | null;
  messagesByConversation: Record<string, MessageDto[]>;
  // Separate from `messagesByConversation` having an entry: a `message.created`
  // broadcast for a conversation the user hasn't opened yet in this session
  // populates `messagesByConversation` with just that one live message, which
  // must not be mistaken by `openConversation` for "history already fetched"
  // (that bug made the real history page, and any earlier messages/tombstones,
  // silently never load once a live message beat the user to opening a chat).
  historyLoadedByConversation: Record<string, boolean>;
  nextCursorByConversation: Record<string, string | null>;
  typingByConversation: Record<string, boolean>;
  membersByConversation: Record<string, ConversationMembershipDto[]>;
  loading: boolean;
  error: string | null;
  realtime: RealtimeClient | null;
  connectionStatus: ConnectionStatus;
  accessToken: string | null;
  notifications: NotificationDto[];
  unreadNotificationCount: number;
  notificationsNextCursor: string | null;
  notificationPreferences: NotificationPreferencesDto | null;

  connectRealtime: (accessToken: string) => void;
  disconnectRealtime: () => void;
  loadConversations: (accessToken: string) => Promise<void>;
  openConversation: (accessToken: string, conversationId: string) => Promise<void>;
  loadOlderMessages: (accessToken: string, conversationId: string) => Promise<void>;
  sendMessage: (accessToken: string, conversationId: string, body: string) => Promise<MessageDto>;
  editMessage: (
    accessToken: string,
    conversationId: string,
    messageId: string,
    body: string,
  ) => Promise<void>;
  deleteMessage: (
    accessToken: string,
    conversationId: string,
    messageId: string,
  ) => Promise<void>;
  addReaction: (
    accessToken: string,
    conversationId: string,
    messageId: string,
    emoji: string,
  ) => Promise<void>;
  removeReaction: (
    accessToken: string,
    conversationId: string,
    messageId: string,
    emoji: string,
  ) => Promise<void>;
  uploadAttachment: (
    accessToken: string,
    conversationId: string,
    messageId: string,
    file: File,
  ) => Promise<void>;
  startDirectConversation: (accessToken: string, username: string) => Promise<ConversationDto>;
  createGroupConversation: (
    accessToken: string,
    name: string,
    usernames: string[],
  ) => Promise<ConversationDto>;
  loadMembers: (accessToken: string, conversationId: string) => Promise<void>;
  addMemberByUsername: (
    accessToken: string,
    conversationId: string,
    username: string,
  ) => Promise<void>;
  removeMember: (
    accessToken: string,
    conversationId: string,
    userId: string,
  ) => Promise<void>;
  sendTyping: (conversationId: string, isTyping: boolean) => void;
  markRead: (conversationId: string, messageId: string) => void;

  loadNotifications: (accessToken: string) => Promise<void>;
  loadUnreadNotificationCount: (accessToken: string) => Promise<void>;
  markNotificationRead: (accessToken: string, notificationId: string) => Promise<void>;
  markAllNotificationsRead: (accessToken: string) => Promise<void>;
  loadNotificationPreferences: (accessToken: string) => Promise<void>;
  updateNotificationPreferences: (
    accessToken: string,
    update: Partial<NotificationPreferencesDto>,
  ) => Promise<void>;
}

export const useChatStore = create<ChatState>((set, get) => ({
  conversations: [],
  activeConversationId: null,
  messagesByConversation: {},
  historyLoadedByConversation: {},
  nextCursorByConversation: {},
  typingByConversation: {},
  membersByConversation: {},
  loading: false,
  error: null,
  realtime: null,
  connectionStatus: "closed",
  accessToken: null,
  notifications: [],
  unreadNotificationCount: 0,
  notificationsNextCursor: null,
  notificationPreferences: null,

  connectRealtime: (accessToken) => {
    get().realtime?.disconnect();
    const client = new RealtimeClient(accessToken);
    client.onEvent((envelope) => handleIncomingEnvelope(set, get, envelope));
    client.onStatusChange((status) => set({ connectionStatus: status }));
    client.connect();
    set({ realtime: client, connectionStatus: client.getStatus(), accessToken });
  },

  disconnectRealtime: () => {
    get().realtime?.disconnect();
    set({ realtime: null, connectionStatus: "closed", accessToken: null });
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

    if (get().historyLoadedByConversation[conversationId]) {
      return;
    }
    const page = await api.listMessages(accessToken, conversationId, { limit: 50 });
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: [...page.data].reverse(),
      },
      historyLoadedByConversation: {
        ...state.historyLoadedByConversation,
        [conversationId]: true,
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
    return message;
  },

  editMessage: async (accessToken, conversationId, messageId, body) => {
    const updated = await api.editMessage(accessToken, messageId, body);
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) =>
          m.id === messageId ? updated : m,
        ),
      },
    }));
  },

  deleteMessage: async (accessToken, conversationId, messageId) => {
    await api.deleteMessage(accessToken, messageId);
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) =>
          m.id === messageId ? { ...m, body: null, is_deleted: true } : m,
        ),
      },
    }));
  },

  addReaction: async (accessToken, conversationId, messageId, emoji) => {
    const result = await api.addReaction(accessToken, messageId, emoji);
    applyReactionUpdate(set, conversationId, messageId, emoji, result.count, true);
  },

  removeReaction: async (accessToken, conversationId, messageId, emoji) => {
    const result = await api.removeReaction(accessToken, messageId, emoji);
    applyReactionUpdate(set, conversationId, messageId, emoji, result.count, false);
  },

  uploadAttachment: async (accessToken, conversationId, messageId, file) => {
    const attachment = await api.uploadAttachment(accessToken, messageId, file);
    set((state) => ({
      messagesByConversation: {
        ...state.messagesByConversation,
        [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) =>
          m.id === messageId ? { ...m, attachments: [...m.attachments, attachment] } : m,
        ),
      },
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

  createGroupConversation: async (accessToken, name, usernames) => {
    const others = await Promise.all(
      usernames.map((username) => api.lookupUser(accessToken, username)),
    );
    const conversation = await api.createGroupConversation(
      accessToken,
      name,
      others.map((u) => u.id),
    );
    set((state) => ({
      conversations: [conversation, ...state.conversations],
    }));
    return conversation;
  },

  loadMembers: async (accessToken, conversationId) => {
    const response = await api.listConversationMembers(accessToken, conversationId);
    set((state) => ({
      membersByConversation: {
        ...state.membersByConversation,
        [conversationId]: response.data,
      },
    }));
  },

  addMemberByUsername: async (accessToken, conversationId, username) => {
    const user = await api.lookupUser(accessToken, username);
    const membership = await api.addConversationMember(accessToken, conversationId, user.id);
    // Only touch `membersByConversation` here — `member_count` is left to the
    // `conversation.member_added` WS broadcast, which the actor (as a
    // conversation member) always receives too. Adjusting it here as well
    // raced against that broadcast and double-counted, since both land as
    // "current value ± 1" rather than one of them setting an absolute value.
    set((state) => {
      const existing = state.membersByConversation[conversationId] ?? EMPTY_MEMBERS;
      // The WS broadcast can land before this REST call resolves and already
      // have appended the same row — don't append a second time.
      if (existing.some((m) => m.user_id === membership.user_id)) return {};
      return {
        membersByConversation: {
          ...state.membersByConversation,
          [conversationId]: [...existing, membership],
        },
      };
    });
  },

  removeMember: async (accessToken, conversationId, userId) => {
    await api.removeConversationMember(accessToken, conversationId, userId);
    // See `addMemberByUsername` above — `member_count` comes from the
    // `conversation.member_removed` broadcast only.
    set((state) => ({
      membersByConversation: {
        ...state.membersByConversation,
        [conversationId]: (state.membersByConversation[conversationId] ?? EMPTY_MEMBERS).filter(
          (m) => m.user_id !== userId,
        ),
      },
    }));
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

  loadNotifications: async (accessToken) => {
    const response = await api.listNotifications(accessToken, { limit: 50 });
    set({
      notifications: response.data,
      notificationsNextCursor: response.next_cursor,
    });
  },

  loadUnreadNotificationCount: async (accessToken) => {
    const { unread_count } = await api.unreadNotificationCount(accessToken);
    set({ unreadNotificationCount: unread_count });
  },

  markNotificationRead: async (accessToken, notificationId) => {
    const updated = await api.markNotificationRead(accessToken, notificationId);
    set((state) => ({
      notifications: state.notifications.map((n) => (n.id === updated.id ? updated : n)),
      unreadNotificationCount: Math.max(0, state.unreadNotificationCount - 1),
    }));
  },

  markAllNotificationsRead: async (accessToken) => {
    await api.markAllNotificationsRead(accessToken);
    set((state) => ({
      notifications: state.notifications.map((n) =>
        n.read_at ? n : { ...n, read_at: new Date().toISOString() },
      ),
      unreadNotificationCount: 0,
    }));
  },

  loadNotificationPreferences: async (accessToken) => {
    const prefs = await api.getNotificationPreferences(accessToken);
    set({ notificationPreferences: prefs });
  },

  updateNotificationPreferences: async (accessToken, update) => {
    const prefs = await api.updateNotificationPreferences(accessToken, update);
    set({ notificationPreferences: prefs });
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
        is_deleted: false,
        reactions: [],
        attachments: [],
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
    case "conversation.member_added": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as MemberAddedPayload;
      const hadConversation = get().conversations.some((c) => c.id === conversationId);
      set((state) => {
        const existingMembers = state.membersByConversation[conversationId];
        const nextMembers =
          existingMembers && !existingMembers.some((m) => m.user_id === payload.user_id)
            ? [
                ...existingMembers,
                {
                  user_id: payload.user_id,
                  username: payload.username,
                  role: payload.role,
                  joined_at: payload.joined_at,
                },
              ]
            : existingMembers;
        return {
          membersByConversation: nextMembers
            ? { ...state.membersByConversation, [conversationId]: nextMembers }
            : state.membersByConversation,
          conversations: state.conversations.map((c) =>
            c.id === conversationId ? { ...c, member_count: payload.member_count } : c,
          ),
        };
      });
      // We (or another existing member's view) learned of a group we didn't
      // have loaded yet — pull the conversation list so it appears in the
      // sidebar instead of staying invisible.
      if (!hadConversation) {
        const token = get().accessToken;
        if (token) {
          void api.listConversations(token).then((response) => {
            set(() => ({ conversations: response.data }));
          });
        }
      }
      break;
    }
    case "conversation.member_removed": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as MemberRemovedPayload;
      const selfUserId = useAuthStore.getState().user?.id;
      const wasRemovedSelf = payload.user_id === selfUserId;
      set((state) => ({
        membersByConversation: state.membersByConversation[conversationId]
          ? {
              ...state.membersByConversation,
              [conversationId]: state.membersByConversation[conversationId].filter(
                (m) => m.user_id !== payload.user_id,
              ),
            }
          : state.membersByConversation,
        conversations: wasRemovedSelf
          ? state.conversations.filter((c) => c.id !== conversationId)
          : state.conversations.map((c) =>
              c.id === conversationId ? { ...c, member_count: payload.member_count } : c,
            ),
        activeConversationId:
          wasRemovedSelf && state.activeConversationId === conversationId
            ? null
            : state.activeConversationId,
      }));
      break;
    }
    case "message.updated": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as MessageUpdatedPayload;
      set((state) => ({
        messagesByConversation: {
          ...state.messagesByConversation,
          [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) =>
            m.id === payload.id ? { ...m, body: payload.body, is_edited: payload.is_edited } : m,
          ),
        },
      }));
      break;
    }
    case "message.deleted": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as MessageDeletedPayload;
      set((state) => ({
        messagesByConversation: {
          ...state.messagesByConversation,
          [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) =>
            m.id === payload.id ? { ...m, body: null, is_deleted: true } : m,
          ),
        },
      }));
      break;
    }
    case "message.reaction_added":
    case "message.reaction_removed": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as ReactionChangedPayload;
      // This broadcast is always about *someone else's* reaction (the actor
      // is excluded from recipients, same convention as message.created), so
      // it never changes whether the viewer themselves has reacted — only
      // the total count. Recomputing `me` from the payload here would wipe
      // out the viewer's own reaction the moment anyone else reacted too.
      applyRemoteReactionCountUpdate(set, conversationId, payload.message_id, payload.emoji, payload.count);
      break;
    }
    case "message.attachment_added": {
      const conversationId = envelope.conversation_id;
      if (!conversationId) return;
      const payload = envelope.payload as AttachmentAddedPayload;
      set((state) => ({
        messagesByConversation: {
          ...state.messagesByConversation,
          [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) =>
            m.id === payload.message_id && !m.attachments.some((a) => a.id === payload.attachment.id)
              ? { ...m, attachments: [...m.attachments, payload.attachment] }
              : m,
          ),
        },
      }));
      break;
    }
    case "notification.created": {
      const payload = envelope.payload as NotificationCreatedPayload;
      set((state) => {
        if (state.notifications.some((n) => n.id === payload.id)) return {};
        const notification: NotificationDto = {
          id: payload.id,
          kind: payload.kind,
          payload: payload.payload,
          read_at: null,
          created_at: payload.created_at,
        };
        return {
          notifications: [notification, ...state.notifications],
          unreadNotificationCount: state.unreadNotificationCount + 1,
        };
      });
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

function applyReactionUpdate(
  set: (fn: (state: ChatState) => Partial<ChatState>) => void,
  conversationId: string,
  messageId: string,
  emoji: string,
  count: number,
  me: boolean,
): void {
  set((state) => ({
    messagesByConversation: {
      ...state.messagesByConversation,
      [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) => {
        if (m.id !== messageId) return m;
        const others = m.reactions.filter((r) => r.emoji !== emoji);
        return { ...m, reactions: count > 0 ? [...others, { emoji, count, me }] : others };
      }),
    },
  }));
}

// Same as `applyReactionUpdate` but preserves whatever `me` the viewer
// already had locally for this emoji, instead of overwriting it — see the
// call site in `handleIncomingEnvelope` for why.
function applyRemoteReactionCountUpdate(
  set: (fn: (state: ChatState) => Partial<ChatState>) => void,
  conversationId: string,
  messageId: string,
  emoji: string,
  count: number,
): void {
  set((state) => ({
    messagesByConversation: {
      ...state.messagesByConversation,
      [conversationId]: (state.messagesByConversation[conversationId] ?? []).map((m) => {
        if (m.id !== messageId) return m;
        const me = m.reactions.find((r) => r.emoji === emoji)?.me ?? false;
        const others = m.reactions.filter((r) => r.emoji !== emoji);
        return { ...m, reactions: count > 0 ? [...others, { emoji, count, me }] : others };
      }),
    },
  }));
}
