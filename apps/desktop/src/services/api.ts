import type { ApiErrorBody, AuthResponse, LoginRequest, RegisterRequest, UserDto } from "../types/auth";
import type {
  ConversationDto,
  ConversationMembershipDto,
  DataResponse,
  MessageDto,
  PagedResponse,
  PublicUserDto,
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

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`${getApiBaseUrl()}${path}`, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...init?.headers,
    },
  });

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

export function logout(accessToken: string): Promise<void> {
  return request<void>("/auth/logout", {
    method: "POST",
    headers: { Authorization: `Bearer ${accessToken}` },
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
