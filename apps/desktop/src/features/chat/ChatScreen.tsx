import { useEffect, useRef, useState } from "react";
import { Avatar } from "../../components/Avatar";
import { ConnectionBanner } from "../../components/ConnectionBanner";
import { CallOverlay } from "../call/CallOverlay";
import { ChannelSidebar } from "../voice/ChannelSidebar";
import { ServerRail, type RailView } from "../voice/ServerRail";
import { VoiceStatusBar } from "../voice/VoiceStatusBar";
import * as api from "../../services/api";
import { useAuthStore } from "../../stores/authStore";
import { useCallStore } from "../../stores/callStore";
import { useChatStore } from "../../stores/chatStore";
import { useServerStore } from "../../stores/serverStore";
import type { MessageDto, NotificationDto } from "../../types/messaging";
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
  const updateProfile = useAuthStore((s) => s.updateProfile);
  const uploadAvatar = useAuthStore((s) => s.uploadAvatar);

  const conversations = useChatStore((s) => s.conversations);
  const activeConversationId = useChatStore((s) => s.activeConversationId);
  const messagesByConversation = useChatStore((s) => s.messagesByConversation);
  const nextCursorByConversation = useChatStore(
    (s) => s.nextCursorByConversation,
  );
  const typingByConversation = useChatStore((s) => s.typingByConversation);
  const error = useChatStore((s) => s.error);
  const connectionStatus = useChatStore((s) => s.connectionStatus);

  const connectRealtime = useChatStore((s) => s.connectRealtime);
  const disconnectRealtime = useChatStore((s) => s.disconnectRealtime);
  const realtimeClient = useChatStore((s) => s.realtime);
  const loadConversations = useChatStore((s) => s.loadConversations);
  const openConversation = useChatStore((s) => s.openConversation);
  const loadOlderMessages = useChatStore((s) => s.loadOlderMessages);
  const sendMessage = useChatStore((s) => s.sendMessage);
  const editMessage = useChatStore((s) => s.editMessage);
  const deleteMessage = useChatStore((s) => s.deleteMessage);
  const addReaction = useChatStore((s) => s.addReaction);
  const removeReaction = useChatStore((s) => s.removeReaction);
  const uploadAttachment = useChatStore((s) => s.uploadAttachment);
  const startDirectConversation = useChatStore(
    (s) => s.startDirectConversation,
  );
  const createGroupConversation = useChatStore((s) => s.createGroupConversation);
  const membersByConversation = useChatStore((s) => s.membersByConversation);
  const loadMembers = useChatStore((s) => s.loadMembers);
  const addMemberByUsername = useChatStore((s) => s.addMemberByUsername);
  const removeMember = useChatStore((s) => s.removeMember);
  const sendTyping = useChatStore((s) => s.sendTyping);
  const markRead = useChatStore((s) => s.markRead);

  const notifications = useChatStore((s) => s.notifications);
  const unreadNotificationCount = useChatStore((s) => s.unreadNotificationCount);
  const notificationPreferences = useChatStore((s) => s.notificationPreferences);
  const loadNotifications = useChatStore((s) => s.loadNotifications);
  const loadUnreadNotificationCount = useChatStore((s) => s.loadUnreadNotificationCount);
  const markNotificationRead = useChatStore((s) => s.markNotificationRead);
  const markAllNotificationsRead = useChatStore((s) => s.markAllNotificationsRead);
  const loadNotificationPreferences = useChatStore((s) => s.loadNotificationPreferences);
  const updateNotificationPreferences = useChatStore((s) => s.updateNotificationPreferences);

  const callPhase = useCallStore((s) => s.phase);
  const loadServers = useServerStore((s) => s.loadServers);
  const servers = useServerStore((s) => s.servers);

  function startCall(calleeId: string, calleeDisplayName: string) {
    if (!accessToken) return;
    void useCallStore
      .getState()
      .startCall(accessToken, calleeId, calleeDisplayName);
  }

  const [view, setView] = useState<RailView>("dm");
  // Deleting a server (by its owner, or by any other member who gets the
  // `server.deleted` WS event) removes it from `servers` — if that's the one
  // currently open, fall back to DM view rather than showing a dead sidebar.
  const effectiveView: RailView =
    typeof view === "object" && !servers.some((s) => s.id === view.serverId)
      ? "dm"
      : view;
  const [draft, setDraft] = useState("");
  const [newChatUsername, setNewChatUsername] = useState("");
  const [showNewChat, setShowNewChat] = useState(false);
  const [newChatError, setNewChatError] = useState<string | null>(null);
  const [showNewGroup, setShowNewGroup] = useState(false);
  const [newGroupName, setNewGroupName] = useState("");
  const [newGroupUsernames, setNewGroupUsernames] = useState("");
  const [newGroupError, setNewGroupError] = useState<string | null>(null);
  const [showMembers, setShowMembers] = useState(false);
  const [addMemberUsername, setAddMemberUsername] = useState("");
  const [memberError, setMemberError] = useState<string | null>(null);
  const [attachError, setAttachError] = useState<string | null>(null);
  const [sendError, setSendError] = useState<string | null>(null);
  const typingTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [showSearch, setShowSearch] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchResults, setSearchResults] = useState<MessageDto[] | null>(null);
  const [searchLoading, setSearchLoading] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [showNotifications, setShowNotifications] = useState(false);
  const [showProfile, setShowProfile] = useState(false);
  const [profileDisplayName, setProfileDisplayName] = useState("");
  const [profileBio, setProfileBio] = useState("");
  const [profileError, setProfileError] = useState<string | null>(null);
  const [profileSaving, setProfileSaving] = useState(false);
  const avatarInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!accessToken) return;
    connectRealtime(accessToken);
    void loadConversations(accessToken);
    void loadServers(accessToken);
    void loadUnreadNotificationCount(accessToken);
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
    setShowMembers(false);
    setMemberError(null);
    await openConversation(accessToken, conversationId);
  }

  async function handleSend(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !activeConversationId || !draft.trim()) return;
    const body = draft;
    setDraft("");
    setSendError(null);
    sendTyping(activeConversationId, false);
    try {
      await sendMessage(accessToken, activeConversationId, body);
    } catch (err) {
      // Restore the draft rather than losing what the user typed — a
      // backend blip/restart (docs/roadmap.md Phase 6's network-failure
      // testing) must not silently eat a message.
      setDraft(body);
      setSendError(err instanceof Error ? err.message : "Could not send message");
    }
  }

  async function handleAttachFile(file: File) {
    if (!accessToken || !activeConversationId) return;
    setAttachError(null);
    const body = draft.trim() || file.name;
    setDraft("");
    sendTyping(activeConversationId, false);
    let message: MessageDto;
    try {
      message = await sendMessage(accessToken, activeConversationId, body);
    } catch (err) {
      // Nothing was sent yet — restore the draft rather than losing it.
      setDraft(body);
      setAttachError(err instanceof Error ? err.message : "Could not send message");
      return;
    }
    try {
      await uploadAttachment(accessToken, activeConversationId, message.id, file);
    } catch (err) {
      // The message itself already sent; only the attachment failed. Don't
      // restore the draft here — re-sending it would duplicate the message.
      setAttachError(err instanceof Error ? err.message : "Could not attach file");
    }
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

  async function handleCreateGroup(e: React.FormEvent) {
    e.preventDefault();
    const usernames = newGroupUsernames
      .split(",")
      .map((u) => u.trim())
      .filter(Boolean);
    if (!accessToken || !newGroupName.trim() || usernames.length === 0) return;
    setNewGroupError(null);
    try {
      const conversation = await createGroupConversation(
        accessToken,
        newGroupName.trim(),
        usernames,
      );
      setNewGroupName("");
      setNewGroupUsernames("");
      setShowNewGroup(false);
      await handleOpenConversation(conversation.id);
    } catch (err) {
      setNewGroupError(
        err instanceof Error ? err.message : "Could not create group",
      );
    }
  }

  async function handleSearch(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !searchQuery.trim()) return;
    setSearchLoading(true);
    setSearchError(null);
    try {
      const response = await api.searchMessages(accessToken, searchQuery.trim());
      setSearchResults(response.data);
    } catch (err) {
      setSearchError(err instanceof Error ? err.message : "Search failed");
    } finally {
      setSearchLoading(false);
    }
  }

  function conversationLabelFor(conversationId: string): string {
    const conversation = conversations.find((c) => c.id === conversationId);
    return conversation ? formatConversationLabel(conversation) : "Conversation";
  }

  async function handleOpenSearchResult(message: MessageDto) {
    setShowSearch(false);
    setSearchResults(null);
    setSearchQuery("");
    await handleOpenConversation(message.conversation_id);
  }

  async function handleToggleNotifications() {
    if (!accessToken) return;
    const next = !showNotifications;
    setShowNotifications(next);
    if (next) {
      await Promise.all([
        loadNotifications(accessToken),
        loadNotificationPreferences(accessToken),
      ]);
    }
  }

  async function handleOpenNotification(notification: NotificationDto) {
    if (!accessToken) return;
    if (!notification.read_at) {
      await markNotificationRead(accessToken, notification.id);
    }
    const conversationId = notification.payload.conversation_id;
    if (typeof conversationId === "string") {
      setShowNotifications(false);
      await handleOpenConversation(conversationId);
    }
  }

  function notificationLabel(notification: NotificationDto): string {
    switch (notification.kind) {
      case "mention":
        return `You were mentioned in ${conversationLabelFor(String(notification.payload.conversation_id))}`;
      case "direct_message":
        return `New message in ${conversationLabelFor(String(notification.payload.conversation_id))}`;
      case "call_missed":
        return "You missed a call";
      default:
        return notification.kind;
    }
  }

  function handleToggleProfile() {
    const next = !showProfile;
    setShowProfile(next);
    setProfileError(null);
    if (next) {
      setProfileDisplayName(user?.display_name ?? "");
      setProfileBio(user?.bio ?? "");
    }
  }

  async function handleSaveProfile(e: React.FormEvent) {
    e.preventDefault();
    setProfileError(null);
    setProfileSaving(true);
    try {
      await updateProfile({ display_name: profileDisplayName.trim(), bio: profileBio });
    } catch (err) {
      setProfileError(err instanceof Error ? err.message : "Could not update profile");
    } finally {
      setProfileSaving(false);
    }
  }

  async function handleAvatarSelected(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    setProfileError(null);
    try {
      await uploadAvatar(file);
    } catch (err) {
      setProfileError(err instanceof Error ? err.message : "Could not upload avatar");
    }
  }

  async function handleToggleMembers() {
    if (!accessToken || !activeConversationId) return;
    const next = !showMembers;
    setShowMembers(next);
    setMemberError(null);
    if (next) {
      await loadMembers(accessToken, activeConversationId);
    }
  }

  async function handleAddMember(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !activeConversationId || !addMemberUsername.trim()) return;
    setMemberError(null);
    try {
      await addMemberByUsername(
        accessToken,
        activeConversationId,
        addMemberUsername.trim(),
      );
      setAddMemberUsername("");
    } catch (err) {
      setMemberError(err instanceof Error ? err.message : "Could not add member");
    }
  }

  async function handleRemoveMember(userId: string) {
    if (!accessToken || !activeConversationId) return;
    setMemberError(null);
    try {
      await removeMember(accessToken, activeConversationId, userId);
    } catch (err) {
      setMemberError(err instanceof Error ? err.message : "Could not remove member");
    }
  }

  return (
    <div className="flex h-full flex-col bg-neutral-950 text-neutral-100">
      <ConnectionBanner status={connectionStatus} />
      <VoiceStatusBar />
      <div className="flex min-h-0 flex-1">
      <CallOverlay />
      <ServerRail
        view={effectiveView}
        onSelectDm={() => setView("dm")}
        onSelectServer={(serverId) => setView({ serverId })}
      />
      <aside className="flex w-72 flex-col border-r border-neutral-800">
        <div className="flex items-center justify-between border-b border-neutral-800 px-4 py-3">
          <button
            onClick={handleToggleProfile}
            className="flex items-center gap-2 text-left"
            title="Edit profile"
          >
            {accessToken && (
              <Avatar
                avatarUrl={user?.avatar_url ?? null}
                displayName={user?.display_name ?? "?"}
                accessToken={accessToken}
                size={32}
              />
            )}
            <span>
              <p className="text-sm font-semibold">{user?.display_name}</p>
              <p className="text-xs text-neutral-500">@{user?.username}</p>
            </span>
          </button>
          <div className="flex items-center gap-2">
            <button
              onClick={() => void handleToggleNotifications()}
              title="Notifications"
              className="relative rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
            >
              🔔
              {unreadNotificationCount > 0 && (
                <span className="absolute -right-1 -top-1 rounded-full bg-indigo-600 px-1 text-[10px] font-semibold">
                  {unreadNotificationCount}
                </span>
              )}
            </button>
            <button
              onClick={() => void logout()}
              className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
            >
              Log out
            </button>
            <button
              onClick={() => void logout(true)}
              title="Revoke every session on every device"
              className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
            >
              Log out everywhere
            </button>
          </div>
        </div>

        {typeof effectiveView === "object" ? (
          <ChannelSidebar serverId={effectiveView.serverId} />
        ) : (
          <>
            <div className="flex flex-col gap-2 border-b border-neutral-800 px-4 py-3">
              {showSearch ? (
                <form onSubmit={(e) => void handleSearch(e)} className="flex flex-col gap-2">
                  <input
                    autoFocus
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder="Search messages…"
                    className="rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-sm"
                  />
                  {searchError && <p className="text-xs text-red-400">{searchError}</p>}
                  <div className="flex gap-2">
                    <button
                      type="submit"
                      disabled={searchLoading || !searchQuery.trim()}
                      className="flex-1 rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500 disabled:opacity-50"
                    >
                      {searchLoading ? "Searching…" : "Search"}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setShowSearch(false);
                        setSearchResults(null);
                        setSearchQuery("");
                        setSearchError(null);
                      }}
                      className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                    >
                      Cancel
                    </button>
                  </div>
                </form>
              ) : (
                <button
                  onClick={() => setShowSearch(true)}
                  className="w-full rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                >
                  🔍 Search messages
                </button>
              )}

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

              {showNewGroup ? (
                <form
                  onSubmit={(e) => void handleCreateGroup(e)}
                  className="flex flex-col gap-2"
                >
                  <input
                    autoFocus
                    value={newGroupName}
                    onChange={(e) => setNewGroupName(e.target.value)}
                    placeholder="group name"
                    className="rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-sm"
                  />
                  <input
                    value={newGroupUsernames}
                    onChange={(e) => setNewGroupUsernames(e.target.value)}
                    placeholder="usernames, comma-separated"
                    className="rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-sm"
                  />
                  {newGroupError && (
                    <p className="text-xs text-red-400">{newGroupError}</p>
                  )}
                  <div className="flex gap-2">
                    <button
                      type="submit"
                      className="flex-1 rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500"
                    >
                      Create
                    </button>
                    <button
                      type="button"
                      onClick={() => setShowNewGroup(false)}
                      className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                    >
                      Cancel
                    </button>
                  </div>
                </form>
              ) : (
                <button
                  onClick={() => setShowNewGroup(true)}
                  className="w-full rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                >
                  + New group
                </button>
              )}
            </div>

            <div className="flex-1 overflow-y-auto">
              {showProfile ? (
                <div className="flex flex-col gap-3 px-4 py-3">
                  <div className="flex items-center justify-between text-xs text-neutral-500">
                    <span>Your profile</span>
                    <button onClick={() => setShowProfile(false)} className="underline">
                      Back to conversations
                    </button>
                  </div>
                  <div className="flex items-center gap-3">
                    {accessToken && (
                      <Avatar
                        avatarUrl={user?.avatar_url ?? null}
                        displayName={user?.display_name ?? "?"}
                        accessToken={accessToken}
                        size={56}
                      />
                    )}
                    <input
                      ref={avatarInputRef}
                      type="file"
                      accept="image/png,image/jpeg,image/gif,image/webp"
                      className="hidden"
                      onChange={(e) => void handleAvatarSelected(e)}
                    />
                    <button
                      type="button"
                      onClick={() => avatarInputRef.current?.click()}
                      className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-900"
                    >
                      Change avatar
                    </button>
                  </div>
                  <form onSubmit={(e) => void handleSaveProfile(e)} className="flex flex-col gap-2">
                    <label className="flex flex-col gap-1 text-xs text-neutral-400">
                      Display name
                      <input
                        value={profileDisplayName}
                        onChange={(e) => setProfileDisplayName(e.target.value)}
                        className="rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-sm text-neutral-100"
                      />
                    </label>
                    <label className="flex flex-col gap-1 text-xs text-neutral-400">
                      Bio
                      <textarea
                        value={profileBio}
                        onChange={(e) => setProfileBio(e.target.value)}
                        rows={3}
                        className="rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-sm text-neutral-100"
                      />
                    </label>
                    {profileError && <p className="text-xs text-red-400">{profileError}</p>}
                    <button
                      type="submit"
                      disabled={profileSaving || !profileDisplayName.trim()}
                      className="rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500 disabled:opacity-50"
                    >
                      {profileSaving ? "Saving…" : "Save profile"}
                    </button>
                  </form>
                </div>
              ) : showNotifications ? (
                <>
                  <div className="flex items-center justify-between px-4 py-2 text-xs text-neutral-500">
                    <span>Notifications</span>
                    <div className="flex gap-2">
                      {unreadNotificationCount > 0 && (
                        <button
                          onClick={() =>
                            accessToken && void markAllNotificationsRead(accessToken)
                          }
                          className="underline"
                        >
                          Mark all read
                        </button>
                      )}
                      <button onClick={() => setShowNotifications(false)} className="underline">
                        Back to conversations
                      </button>
                    </div>
                  </div>
                  {notificationPreferences && (
                    <div className="flex flex-col gap-1 border-b border-neutral-900 px-4 py-2 text-xs text-neutral-400">
                      <label className="flex items-center gap-2">
                        <input
                          type="checkbox"
                          checked={notificationPreferences.mentions_enabled}
                          onChange={(e) =>
                            accessToken &&
                            void updateNotificationPreferences(accessToken, {
                              mentions_enabled: e.target.checked,
                            })
                          }
                        />
                        Mentions
                      </label>
                      <label className="flex items-center gap-2">
                        <input
                          type="checkbox"
                          checked={notificationPreferences.direct_messages_enabled}
                          onChange={(e) =>
                            accessToken &&
                            void updateNotificationPreferences(accessToken, {
                              direct_messages_enabled: e.target.checked,
                            })
                          }
                        />
                        Direct messages
                      </label>
                      <label className="flex items-center gap-2">
                        <input
                          type="checkbox"
                          checked={notificationPreferences.calls_enabled}
                          onChange={(e) =>
                            accessToken &&
                            void updateNotificationPreferences(accessToken, {
                              calls_enabled: e.target.checked,
                            })
                          }
                        />
                        Missed calls
                      </label>
                    </div>
                  )}
                  {notifications.length === 0 && (
                    <p className="px-4 py-3 text-xs text-neutral-500">No notifications yet.</p>
                  )}
                  {notifications.map((notification) => (
                    <button
                      key={notification.id}
                      onClick={() => void handleOpenNotification(notification)}
                      className="flex w-full flex-col items-start gap-0.5 border-b border-neutral-900 px-4 py-2 text-left hover:bg-neutral-900"
                    >
                      <span
                        className={`text-sm ${notification.read_at ? "text-neutral-500" : "text-neutral-100"}`}
                      >
                        {notificationLabel(notification)}
                      </span>
                      {!notification.read_at && (
                        <span className="h-1.5 w-1.5 rounded-full bg-indigo-500" />
                      )}
                    </button>
                  ))}
                </>
              ) : searchResults !== null ? (
                <>
                  <div className="flex items-center justify-between px-4 py-2 text-xs text-neutral-500">
                    <span>
                      {searchResults.length} result{searchResults.length === 1 ? "" : "s"}
                    </span>
                    <button onClick={() => setSearchResults(null)} className="underline">
                      Back to conversations
                    </button>
                  </div>
                  {searchResults.length === 0 && (
                    <p className="px-4 py-3 text-xs text-neutral-500">No messages found.</p>
                  )}
                  {searchResults.map((message) => (
                    <button
                      key={message.id}
                      onClick={() => void handleOpenSearchResult(message)}
                      className="flex w-full flex-col items-start gap-0.5 border-b border-neutral-900 px-4 py-2 text-left hover:bg-neutral-900"
                    >
                      <span className="text-xs font-medium text-neutral-400">
                        {conversationLabelFor(message.conversation_id)}
                      </span>
                      <span className="w-full truncate text-sm text-neutral-100">
                        {message.body}
                      </span>
                    </button>
                  ))}
                </>
              ) : (
                <>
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
                </>
              )}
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
                {activeConversation.kind === "group" && (
                  <span className="ml-2 text-xs font-normal text-neutral-500">
                    {activeConversation.member_count} members
                  </span>
                )}
              </p>
              <div className="flex gap-2">
                {activeConversation.kind === "group" && (
                  <button
                    onClick={() => void handleToggleMembers()}
                    className="rounded-md border border-neutral-700 px-3 py-1 text-xs hover:bg-neutral-900"
                  >
                    {showMembers ? "Hide members" : "Members"}
                  </button>
                )}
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
            </div>
            {activeConversation.kind === "group" && showMembers && (
              <div className="border-b border-neutral-800 bg-neutral-900/50 px-4 py-3 text-sm">
                {(() => {
                  const members =
                    membersByConversation[activeConversation.id] ?? [];
                  const selfRole = members.find((m) => m.user_id === user?.id)?.role;
                  const canManage = selfRole === "owner" || selfRole === "admin";
                  return (
                    <>
                      <ul className="flex flex-col gap-1">
                        {members.map((m) => (
                          <li
                            key={m.user_id}
                            className="flex items-center justify-between text-xs"
                          >
                            <span>
                              {m.username}{" "}
                              <span className="text-neutral-500">({m.role})</span>
                            </span>
                            {canManage && m.role !== "owner" && m.user_id !== user?.id && (
                              <button
                                onClick={() => void handleRemoveMember(m.user_id)}
                                className="text-neutral-500 hover:text-red-400"
                              >
                                Remove
                              </button>
                            )}
                          </li>
                        ))}
                      </ul>
                      {canManage && (
                        <form
                          onSubmit={(e) => void handleAddMember(e)}
                          className="mt-2 flex gap-2"
                        >
                          <input
                            value={addMemberUsername}
                            onChange={(e) => setAddMemberUsername(e.target.value)}
                            placeholder="username to add"
                            className="flex-1 rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-xs"
                          />
                          <button
                            type="submit"
                            className="rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500"
                          >
                            Add
                          </button>
                        </form>
                      )}
                      {memberError && (
                        <p className="mt-1 text-xs text-red-400">{memberError}</p>
                      )}
                    </>
                  );
                })()}
              </div>
            )}
            <MessageThread
              messages={activeMessages}
              currentUserId={user?.id ?? ""}
              accessToken={accessToken ?? ""}
              hasMore={Boolean(nextCursorByConversation[activeConversation.id])}
              isTyping={isTyping}
              onLoadOlder={() => {
                if (accessToken)
                  void loadOlderMessages(accessToken, activeConversation.id);
              }}
              onEditMessage={(messageId, body) => {
                if (accessToken)
                  void editMessage(accessToken, activeConversation.id, messageId, body);
              }}
              onDeleteMessage={(messageId) => {
                if (accessToken)
                  void deleteMessage(accessToken, activeConversation.id, messageId);
              }}
              onAddReaction={(messageId, emoji) => {
                if (accessToken)
                  void addReaction(accessToken, activeConversation.id, messageId, emoji);
              }}
              onRemoveReaction={(messageId, emoji) => {
                if (accessToken)
                  void removeReaction(accessToken, activeConversation.id, messageId, emoji);
              }}
            />
            {(sendError ?? attachError) && (
              <p className="border-t border-neutral-800 px-3 pt-2 text-xs text-red-400">
                {sendError ?? attachError}
              </p>
            )}
            <form
              onSubmit={(e) => void handleSend(e)}
              className="flex gap-2 border-t border-neutral-800 p-3"
            >
              <input
                ref={fileInputRef}
                type="file"
                className="hidden"
                onChange={(e) => {
                  const file = e.target.files?.[0];
                  e.target.value = "";
                  if (file) void handleAttachFile(file);
                }}
              />
              <button
                type="button"
                onClick={() => fileInputRef.current?.click()}
                title="Attach a file"
                className="rounded-md border border-neutral-700 px-3 py-2 text-sm hover:bg-neutral-900"
              >
                📎
              </button>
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
    </div>
  );
}
