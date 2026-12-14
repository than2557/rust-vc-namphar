import type {
  ApiErrorBody,
  AuthResponse,
  LoginRequest,
  RegisterRequest,
  UpdateCurrentUserRequest,
  UserDto,
} from "../types/auth";
import type {
  AttachmentDto,
  ConversationDto,
  ConversationMembershipDto,
  DataResponse,
  MessageDto,
  NotificationDto,
  NotificationPreferencesDto,
  PagedResponse,
  PublicUserDto,
  ReactionCountDto,
  UnreadCountDto,
} from "../types/messaging";
import type {
  CallDto,
  ChannelCreatedDto,
  ChannelTokenResponse,
  IceServersResponse,
  JoinChannelResponse,
  ServerDto,
  ServerWithChannelsDto,
} from "../types/voice";
import { getApiBaseUrl } from "./serverConfig";

export class ApiError extends Error {
  code: string;
  status: number;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
  }
}

async function parseResponse<T>(response: Response): Promise<T> {
  if (!response.ok) {
    let body: ApiErrorBody | null = null;
    try {
      body = (await response.json()) as ApiErrorBody;
    } catch {
      // response body wasn't JSON; fall through to the generic message below
    }
    throw new ApiError(
      response.status,
      body?.error.code ?? "unknown_error",
      body?.error.message ?? `Request failed with status ${response.status}`,
    );
  }

  if (response.status === 204) {
    return undefined as T;
  }
  const text = await response.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`${getApiBaseUrl()}${path}`, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...init?.headers,
    },
  });
  return parseResponse<T>(response);
}

/// Like `request`, but for a `FormData` body (file upload) — the browser
/// must set its own `Content-Type: multipart/form-data; boundary=...`, so
/// unlike `request` this never forces a `Content-Type` header.
async function requestMultipart<T>(
  path: string,
  accessToken: string,
  formData: FormData,
): Promise<T> {
  const response = await fetch(`${getApiBaseUrl()}${path}`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: formData,
  });
  return parseResponse<T>(response);
}

export function register(body: RegisterRequest): Promise<UserDto> {
  return request<UserDto>("/auth/register", {
    method: "POST",
    body: JSON.stringify(body),
  });
}

export function login(body: LoginRequest): Promise<AuthResponse> {
  return request<AuthResponse>("/auth/login", {
    method: "POST",
    body: JSON.stringify(body),
  });
}

export function refresh(refreshToken: string): Promise<AuthResponse> {
  return request<AuthResponse>("/auth/refresh", {
    method: "POST",
    body: JSON.stringify({ refresh_token: refreshToken }),
  });
}

export function logout(accessToken: string, allDevices = false): Promise<void> {
  return request<void>("/auth/logout", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ all_devices: allDevices }),
  });
}

export function me(accessToken: string): Promise<UserDto> {
  return request<UserDto>("/auth/me", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function lookupUser(accessToken: string, username: string): Promise<PublicUserDto> {
  return request<PublicUserDto>(`/users/lookup?username=${encodeURIComponent(username)}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function getCurrentUser(accessToken: string): Promise<UserDto> {
  return request<UserDto>("/users/me", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function updateCurrentUser(
  accessToken: string,
  update: UpdateCurrentUserRequest,
): Promise<UserDto> {
  return request<UserDto>("/users/me", {
    method: "PATCH",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify(update),
  });
}

export function getPublicProfile(accessToken: string, userId: string): Promise<PublicUserDto> {
  return request<PublicUserDto>(`/users/${userId}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function uploadAvatar(accessToken: string, file: File): Promise<UserDto> {
  const formData = new FormData();
  formData.append("file", file, file.name);
  return requestMultipart<UserDto>("/users/me/avatar", accessToken, formData);
}

/// Avatar downloads require the usual `Authorization` header (same reason
/// as `fetchAttachmentBlob`), so callers fetch the blob and point an
/// element at the resulting object URL instead of using `avatarUrl`
/// directly as an `<img src>`.
export async function fetchAvatarBlob(accessToken: string, avatarUrl: string): Promise<Blob> {
  const response = await fetch(`${getApiBaseUrl()}${avatarUrl}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
  if (!response.ok) {
    throw new ApiError(
      response.status,
      "avatar_download_failed",
      `Failed to download avatar (status ${response.status})`,
    );
  }
  return response.blob();
}

export function listConversations(accessToken: string): Promise<DataResponse<ConversationDto>> {
  return request<DataResponse<ConversationDto>>("/conversations", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function createDirectConversation(
  accessToken: string,
  otherUserId: string,
): Promise<ConversationDto> {
  return request<ConversationDto>("/conversations", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ kind: "direct", member_ids: [otherUserId] }),
  });
}

export function createGroupConversation(
  accessToken: string,
  name: string,
  memberIds: string[],
): Promise<ConversationDto> {
  return request<ConversationDto>("/conversations", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ kind: "group", name, member_ids: memberIds }),
  });
}

export function getConversation(
  accessToken: string,
  conversationId: string,
): Promise<ConversationDto> {
  return request<ConversationDto>(`/conversations/${conversationId}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function listConversationMembers(
  accessToken: string,
  conversationId: string,
): Promise<DataResponse<ConversationMembershipDto>> {
  return request<DataResponse<ConversationMembershipDto>>(
    `/conversations/${conversationId}/members`,
    { headers: { Authorization: `Bearer ${accessToken}` } },
  );
}

export function addConversationMember(
  accessToken: string,
  conversationId: string,
  userId: string,
): Promise<ConversationMembershipDto> {
  return request<ConversationMembershipDto>(
    `/conversations/${conversationId}/members`,
    {
      method: "POST",
      headers: { Authorization: `Bearer ${accessToken}` },
      body: JSON.stringify({ user_id: userId }),
    },
  );
}

export function removeConversationMember(
  accessToken: string,
  conversationId: string,
  userId: string,
): Promise<void> {
  return request<void>(`/conversations/${conversationId}/members/${userId}`, {
    method: "DELETE",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function listMessages(
  accessToken: string,
  conversationId: string,
  opts?: { limit?: number; before?: string },
): Promise<PagedResponse<MessageDto>> {
  const params = new URLSearchParams();
  if (opts?.limit) params.set("limit", String(opts.limit));
  if (opts?.before) params.set("before", opts.before);
  const query = params.toString();
  return request<PagedResponse<MessageDto>>(
    `/conversations/${conversationId}/messages${query ? `?${query}` : ""}`,
    { headers: { Authorization: `Bearer ${accessToken}` } },
  );
}

export function searchMessages(
  accessToken: string,
  query: string,
  limit?: number,
): Promise<DataResponse<MessageDto>> {
  const params = new URLSearchParams({ q: query });
  if (limit) params.set("limit", String(limit));
  return request<DataResponse<MessageDto>>(`/messages/search?${params.toString()}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function sendMessage(
  accessToken: string,
  conversationId: string,
  body: string,
): Promise<MessageDto> {
  return request<MessageDto>(`/conversations/${conversationId}/messages`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ body }),
  });
}

export function editMessage(
  accessToken: string,
  messageId: string,
  body: string,
): Promise<MessageDto> {
  return request<MessageDto>(`/messages/${messageId}`, {
    method: "PATCH",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ body }),
  });
}

export function deleteMessage(accessToken: string, messageId: string): Promise<void> {
  return request<void>(`/messages/${messageId}`, {
    method: "DELETE",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function addReaction(
  accessToken: string,
  messageId: string,
  emoji: string,
): Promise<ReactionCountDto> {
  return request<ReactionCountDto>(`/messages/${messageId}/reactions`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ emoji }),
  });
}

export function removeReaction(
  accessToken: string,
  messageId: string,
  emoji: string,
): Promise<ReactionCountDto> {
  return request<ReactionCountDto>(
    `/messages/${messageId}/reactions/${encodeURIComponent(emoji)}`,
    {
      method: "DELETE",
      headers: { Authorization: `Bearer ${accessToken}` },
    },
  );
}

export function uploadAttachment(
  accessToken: string,
  messageId: string,
  file: File,
): Promise<AttachmentDto> {
  const formData = new FormData();
  formData.append("file", file, file.name);
  return requestMultipart<AttachmentDto>(
    `/messages/${messageId}/attachments`,
    accessToken,
    formData,
  );
}

/// Attachment downloads require the usual `Authorization` header (the route
/// has no query-param auth fallback), so a plain `<img src>`/`<a href>` can't
/// address it directly — callers fetch the blob and point an element at the
/// resulting object URL instead.
export async function fetchAttachmentBlob(
  accessToken: string,
  attachmentId: string,
): Promise<Blob> {
  const response = await fetch(`${getApiBaseUrl()}/attachments/${attachmentId}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
  if (!response.ok) {
    throw new ApiError(
      response.status,
      "attachment_download_failed",
      `Failed to download attachment (status ${response.status})`,
    );
  }
  return response.blob();
}

export function listNotifications(
  accessToken: string,
  opts?: { limit?: number; before?: string },
): Promise<PagedResponse<NotificationDto>> {
  const params = new URLSearchParams();
  if (opts?.limit) params.set("limit", String(opts.limit));
  if (opts?.before) params.set("before", opts.before);
  const query = params.toString();
  return request<PagedResponse<NotificationDto>>(
    `/notifications${query ? `?${query}` : ""}`,
    { headers: { Authorization: `Bearer ${accessToken}` } },
  );
}

export function unreadNotificationCount(accessToken: string): Promise<UnreadCountDto> {
  return request<UnreadCountDto>("/notifications/unread-count", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function markNotificationRead(
  accessToken: string,
  notificationId: string,
): Promise<NotificationDto> {
  return request<NotificationDto>(`/notifications/${notificationId}/read`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function markAllNotificationsRead(accessToken: string): Promise<void> {
  return request<void>("/notifications/read-all", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function getNotificationPreferences(
  accessToken: string,
): Promise<NotificationPreferencesDto> {
  return request<NotificationPreferencesDto>("/notifications/preferences", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function updateNotificationPreferences(
  accessToken: string,
  update: Partial<NotificationPreferencesDto>,
): Promise<NotificationPreferencesDto> {
  return request<NotificationPreferencesDto>("/notifications/preferences", {
    method: "PATCH",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify(update),
  });
}

export function placeCall(accessToken: string, calleeId: string): Promise<CallDto> {
  return request<CallDto>("/voice/calls", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ callee_id: calleeId }),
  });
}

export function acceptCall(accessToken: string, callId: string): Promise<CallDto> {
  return request<CallDto>(`/voice/calls/${callId}/accept`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function rejectCall(accessToken: string, callId: string): Promise<CallDto> {
  return request<CallDto>(`/voice/calls/${callId}/reject`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function endCall(accessToken: string, callId: string): Promise<CallDto> {
  return request<CallDto>(`/voice/calls/${callId}/end`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function getIceServers(accessToken: string): Promise<IceServersResponse> {
  return request<IceServersResponse>("/voice/ice-servers", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

// --- Phase 4: servers + persistent voice channels ---

export function listServers(accessToken: string): Promise<DataResponse<ServerDto>> {
  return request<DataResponse<ServerDto>>("/servers", {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function createServer(accessToken: string, name: string): Promise<ServerDto> {
  return request<ServerDto>("/servers", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ name }),
  });
}

export function joinServer(accessToken: string, serverId: string): Promise<void> {
  return request<void>(`/servers/${serverId}/join`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function getServer(accessToken: string, serverId: string): Promise<ServerWithChannelsDto> {
  return request<ServerWithChannelsDto>(`/servers/${serverId}`, {
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function deleteServer(accessToken: string, serverId: string): Promise<void> {
  return request<void>(`/servers/${serverId}`, {
    method: "DELETE",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function createChannel(
  accessToken: string,
  serverId: string,
  name: string,
): Promise<ChannelCreatedDto> {
  return request<ChannelCreatedDto>(`/servers/${serverId}/channels`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ name }),
  });
}

export function deleteChannel(accessToken: string, channelId: string): Promise<void> {
  return request<void>(`/voice/channels/${channelId}`, {
    method: "DELETE",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function joinChannel(
  accessToken: string,
  channelId: string,
): Promise<JoinChannelResponse> {
  return request<JoinChannelResponse>(`/voice/channels/${channelId}/join`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function leaveChannel(accessToken: string, channelId: string): Promise<void> {
  return request<void>(`/voice/channels/${channelId}/leave`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function mintChannelToken(
  accessToken: string,
  channelId: string,
): Promise<ChannelTokenResponse> {
  return request<ChannelTokenResponse>(`/voice/channels/${channelId}/token`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
  });
}

export function kickParticipant(
  accessToken: string,
  channelId: string,
  userId: string,
): Promise<void> {
  return request<void>(`/voice/channels/${channelId}/kick`, {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ user_id: userId }),
  });
}
