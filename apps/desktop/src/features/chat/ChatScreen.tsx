import { useEffect, useRef, useState } from "react";
import { CallOverlay } from "../call/CallOverlay";
import { ChannelSidebar } from "../voice/ChannelSidebar";
import { ServerRail, type RailView } from "../voice/ServerRail";
import { VoiceStatusBar } from "../voice/VoiceStatusBar";
import { useAuthStore } from "../../stores/authStore";
import { useCallStore } from "../../stores/callStore";
import { useChatStore } from "../../stores/chatStore";
import { useServerStore } from "../../stores/serverStore";
import { MessageThread } from "./MessageThread";

function formatConversationLabel(conversation: {
  name: string | null;
  other_user: { display_name: string; username: string } | null;
}): string {
  if (conversation.other_user) {
    return conversation.other_user.display_name;
  }
  return conversation.name ?? "Conversation";
}

export function ChatScreen() {
  const user = useAuthStore((s) => s.user);
  const accessToken = useAuthStore((s) => s.accessToken);
  const logout = useAuthStore((s) => s.logout);

  const conversations = useChatStore((s) => s.conversations);
  const activeConversationId = useChatStore((s) => s.activeConversationId);
  const messagesByConversation = useChatStore((s) => s.messagesByConversation);
  const nextCursorByConversation = useChatStore(
    (s) => s.nextCursorByConversation,
  );
  const typingByConversation = useChatStore((s) => s.typingByConversation);
  const error = useChatStore((s) => s.error);

  const connectRealtime = useChatStore((s) => s.connectRealtime);
  const disconnectRealtime = useChatStore((s) => s.disconnectRealtime);
  const realtimeClient = useChatStore((s) => s.realtime);
  const loadConversations = useChatStore((s) => s.loadConversations);
  const openConversation = useChatStore((s) => s.openConversation);
  const loadOlderMessages = useChatStore((s) => s.loadOlderMessages);
  const sendMessage = useChatStore((s) => s.sendMessage);
  const startDirectConversation = useChatStore(
    (s) => s.startDirectConversation,
  );
  const sendTyping = useChatStore((s) => s.sendTyping);
  const markRead = useChatStore((s) => s.markRead);

  const callPhase = useCallStore((s) => s.phase);
  const loadServers = useServerStore((s) => s.loadServers);

  function startCall(calleeId: string, calleeDisplayName: string) {
    if (!accessToken) return;
    void useCallStore
      .getState()
      .startCall(accessToken, calleeId, calleeDisplayName);
  }

  const [view, setView] = useState<RailView>("dm");
  const [draft, setDraft] = useState("");
  const [newChatUsername, setNewChatUsername] = useState("");
  const [showNewChat, setShowNewChat] = useState(false);
  const [newChatError, setNewChatError] = useState<string | null>(null);
  const typingTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (!accessToken) return;
    connectRealtime(accessToken);
    void loadConversations(accessToken);
    void loadServers(accessToken);
    return () => disconnectRealtime();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accessToken]);

  useEffect(() => {
    if (!realtimeClient) return;
    const offCall = realtimeClient.onEvent((envelope) =>
      useCallStore.getState().handleEnvelope(envelope),
    );
    const offServer = realtimeClient.onEvent((envelope) =>
      useServerStore.getState().handleEnvelope(envelope),
    );
    return () => {
      offCall();
      offServer();
    };
  }, [realtimeClient]);

  const activeMessages = activeConversationId
    ? (messagesByConversation[activeConversationId] ?? [])
    : [];
  const activeConversation =
    conversations.find((c) => c.id === activeConversationId) ?? null;
  const isTyping = activeConversationId
    ? (typingByConversation[activeConversationId] ?? false)
    : false;

  useEffect(() => {
    if (!activeConversationId || !user) return;
    const last = activeMessages[activeMessages.length - 1];
    if (last && last.sender_id && last.sender_id !== user.id) {
      markRead(activeConversationId, last.id);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeConversationId, activeMessages.length]);

  async function handleOpenConversation(conversationId: string) {
    if (!accessToken) return;
    await openConversation(accessToken, conversationId);
  }

  async function handleSend(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !activeConversationId || !draft.trim()) return;
    const body = draft;
    setDraft("");
    sendTyping(activeConversationId, false);
    await sendMessage(accessToken, activeConversationId, body);
  }

  function handleDraftChange(value: string) {
    setDraft(value);
    if (!activeConversationId) return;
    sendTyping(activeConversationId, true);
    if (typingTimeoutRef.current) clearTimeout(typingTimeoutRef.current);
    typingTimeoutRef.current = setTimeout(
      () => sendTyping(activeConversationId, false),
      2000,
    );
  }

  async function handleStartConversation(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !newChatUsername.trim()) return;
    setNewChatError(null);
    try {
      const conversation = await startDirectConversation(
        accessToken,
        newChatUsername.trim(),
      );
      setNewChatUsername("");
      setShowNewChat(false);
      await handleOpenConversation(conversation.id);
    } catch (err) {
      setNewChatError(
        err instanceof Error ? err.message : "Could not start conversation",
      );
    }
  }

  return (
    <div className="flex h-screen bg-neutral-950 text-neutral-100">
      <CallOverlay />
      <VoiceStatusBar />
      <ServerRail
        view={view}
        onSelectDm={() => setView("dm")}
        onSelectServer={(serverId) => setView({ serverId })}
      />
      <aside className="flex w-72 flex-col border-r border-neutral-800">
        <div className="flex items-center justify-between border-b border-neutral-800 px-4 py-3">
          <div>
            <p className="text-sm font-semibold">{user?.display_name}</p>
            <p className="text-xs text-neutral-500">@{user?.username}</p>
          </div>
          <button
            onClick={() => void logout()}
            className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
          >
            Log out
          </button>
        </div>

        {typeof view === "object" ? (
          <ChannelSidebar serverId={view.serverId} />
        ) : (
          <>
            <div className="border-b border-neutral-800 px-4 py-3">
              {showNewChat ? (
                <form
                  onSubmit={(e) => void handleStartConversation(e)}
                  className="flex flex-col gap-2"
                >
                  <input
                    autoFocus
                    value={newChatUsername}
                    onChange={(e) => setNewChatUsername(e.target.value)}
                    placeholder="username"
                    className="rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-sm"
                  />
                  {newChatError && (
                    <p className="text-xs text-red-400">{newChatError}</p>
                  )}
                  <div className="flex gap-2">
                    <button
                      type="submit"
                      className="flex-1 rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500"
                    >
                      Start
                    </button>
                    <button
                      type="button"
                      onClick={() => setShowNewChat(false)}
                      className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                    >
                      Cancel
                    </button>
                  </div>
                </form>
              ) : (
                <button
                  onClick={() => setShowNewChat(true)}
                  className="w-full rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                >
                  + New direct message
                </button>
              )}
            </div>

            <div className="flex-1 overflow-y-auto">
              {error && (
                <p className="px-4 py-2 text-xs text-red-400">{error}</p>
              )}
              {conversations.length === 0 && !error && (
                <p className="px-4 py-3 text-xs text-neutral-500">
                  No conversations yet.
                </p>
              )}
              {conversations.map((conversation) => (
                <button
                  key={conversation.id}
                  onClick={() => void handleOpenConversation(conversation.id)}
                  className={`flex w-full items-center justify-between px-4 py-3 text-left text-sm hover:bg-neutral-900 ${
                    conversation.id === activeConversationId
                      ? "bg-neutral-900"
                      : ""
                  }`}
                >
                  <span className="truncate">
                    {formatConversationLabel(conversation)}
                  </span>
                  {conversation.unread_count > 0 && (
                    <span className="ml-2 rounded-full bg-indigo-600 px-1.5 py-0.5 text-[10px] font-semibold">
                      {conversation.unread_count}
                    </span>
                  )}
                </button>
              ))}
            </div>
          </>
        )}
      </aside>

      <main className="flex flex-1 flex-col">
        {activeConversation ? (
          <>
            <div className="flex items-center justify-between border-b border-neutral-800 px-4 py-3">
              <p className="text-sm font-semibold">
                {formatConversationLabel(activeConversation)}
              </p>
              {activeConversation.other_user && (
                <button
                  onClick={() => {
                    const other = activeConversation.other_user;
                    if (other && callPhase === "idle") {
                      void startCall(other.id, other.display_name);
                    }
                  }}
                  disabled={callPhase !== "idle"}
                  className="rounded-md border border-neutral-700 px-3 py-1 text-xs hover:bg-neutral-900 disabled:opacity-50"
                >
                  Call
                </button>
              )}
            </div>
            <MessageThread
              messages={activeMessages}
              currentUserId={user?.id ?? ""}
              hasMore={Boolean(nextCursorByConversation[activeConversation.id])}
              isTyping={isTyping}
              onLoadOlder={() => {
                if (accessToken)
                  void loadOlderMessages(accessToken, activeConversation.id);
              }}
            />
            <form
              onSubmit={(e) => void handleSend(e)}
              className="flex gap-2 border-t border-neutral-800 p-3"
            >
              <input
                value={draft}
                onChange={(e) => handleDraftChange(e.target.value)}
                placeholder="Message…"
                className="flex-1 rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-sm"
              />
              <button
                type="submit"
                disabled={!draft.trim()}
                className="rounded-md bg-indigo-600 px-4 py-2 text-sm font-medium hover:bg-indigo-500 disabled:opacity-50"
              >
                Send
              </button>
            </form>
          </>
        ) : (
          <div className="flex flex-1 items-center justify-center text-sm text-neutral-500">
            Select a conversation or start a new one.
          </div>
        )}
      </main>
    </div>
  );
}
