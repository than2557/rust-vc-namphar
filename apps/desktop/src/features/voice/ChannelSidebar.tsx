import { useEffect, useState } from "react";
import { useAuthStore } from "../../stores/authStore";
import { useServerStore } from "../../stores/serverStore";
import type { VoiceChannelDto, VoiceChannelMemberDto } from "../../types/voice";

interface ChannelSidebarProps {
  serverId: string;
}

// A fresh `[]` literal as a selector fallback is a new reference on every
// render, which makes Zustand's `useSyncExternalStore` integration think the
// store changed on every render and spin into "Maximum update depth
// exceeded" — found live while smoke-testing this screen. Share one stable
// empty array instead.
const EMPTY_CHANNELS: VoiceChannelDto[] = [];

function MemberRow({
  member,
  isOwner,
  isSelf,
  onKick,
}: {
  member: VoiceChannelMemberDto;
  isOwner: boolean;
  isSelf: boolean;
  onKick: () => void;
}) {
  return (
    <div className="flex items-center justify-between py-1 pl-6 pr-2 text-xs text-neutral-400">
      <span className="flex items-center gap-1.5 truncate">
        <span
          className={`h-1.5 w-1.5 rounded-full ${
            member.is_speaking ? "bg-emerald-400" : "bg-neutral-700"
          }`}
        />
        <span className="truncate">{isSelf ? "You" : member.user_id}</span>
        {member.is_muted && <span title="Muted">🔇</span>}
      </span>
      {isOwner && !isSelf && (
        <button
          onClick={onKick}
          title="Kick"
          className="text-[10px] text-red-400 opacity-0 hover:underline group-hover:opacity-100"
        >
          Kick
        </button>
      )}
    </div>
  );
}

export function ChannelSidebar({ serverId }: ChannelSidebarProps) {
  const accessToken = useAuthStore((s) => s.accessToken);
  const userId = useAuthStore((s) => s.user?.id);

  const servers = useServerStore((s) => s.servers);
  const channels = useServerStore((s) => s.channelsByServer[serverId] ?? EMPTY_CHANNELS);
  const activeChannelId = useServerStore((s) => s.activeChannelId);
  const voiceConnectionState = useServerStore((s) => s.voiceConnectionState);
  const error = useServerStore((s) => s.error);

  const openServer = useServerStore((s) => s.openServer);
  const createChannel = useServerStore((s) => s.createChannel);
  const deleteChannel = useServerStore((s) => s.deleteChannel);
  const deleteServer = useServerStore((s) => s.deleteServer);
  const joinVoiceChannel = useServerStore((s) => s.joinVoiceChannel);
  const kickParticipant = useServerStore((s) => s.kickParticipant);

  const [newChannelName, setNewChannelName] = useState("");
  const [localError, setLocalError] = useState<string | null>(null);

  const server = servers.find((s) => s.id === serverId);
  const isOwner = Boolean(server && userId && server.owner_id === userId);

  useEffect(() => {
    if (!accessToken) return;
    void openServer(accessToken, serverId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accessToken, serverId]);

  async function handleCreateChannel(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !newChannelName.trim()) return;
    setLocalError(null);
    try {
      await createChannel(accessToken, serverId, newChannelName.trim());
      setNewChannelName("");
    } catch (err) {
      setLocalError(
        err instanceof Error ? err.message : "Could not create channel",
      );
    }
  }

  async function handleJoin(channel: VoiceChannelDto) {
    if (!accessToken) return;
    setLocalError(null);
    try {
      await joinVoiceChannel(accessToken, channel.id);
    } catch (err) {
      setLocalError(
        err instanceof Error ? err.message : "Could not join channel",
      );
    }
  }

  async function handleDeleteChannel(channelId: string) {
    if (!accessToken) return;
    try {
      await deleteChannel(accessToken, channelId);
    } catch (err) {
      setLocalError(
        err instanceof Error ? err.message : "Could not delete channel",
      );
    }
  }

  async function handleCopyId() {
    try {
      await navigator.clipboard.writeText(serverId);
    } catch {
      setLocalError("Could not copy to clipboard");
    }
  }

  async function handleDeleteServer() {
    if (
      !accessToken ||
      !window.confirm(
        `Delete "${server?.name ?? "this server"}"? This removes it and all its voice channels for every member. This can't be undone.`,
      )
    ) {
      return;
    }
    try {
      await deleteServer(accessToken, serverId);
    } catch (err) {
      setLocalError(
        err instanceof Error ? err.message : "Could not delete server",
      );
    }
  }

  async function handleKick(channelId: string, targetUserId: string) {
    if (!accessToken) return;
    try {
      await kickParticipant(accessToken, channelId, targetUserId);
    } catch (err) {
      setLocalError(
        err instanceof Error ? err.message : "Could not kick participant",
      );
    }
  }

  return (
    <div className="flex flex-1 flex-col overflow-hidden">
      <div className="border-b border-neutral-800 px-4 py-3">
        <div className="flex items-center justify-between gap-2">
          <p className="truncate text-sm font-semibold">
            {server?.name ?? "Server"}
          </p>
          <div className="flex shrink-0 items-center gap-2">
            <button
              onClick={() => void handleCopyId()}
              title="Copy server ID to invite someone"
              className="text-xs text-neutral-500 hover:text-neutral-300"
            >
              Copy ID
            </button>
            {isOwner && (
              <button
                onClick={() => void handleDeleteServer()}
                title="Delete server"
                className="text-xs text-neutral-500 hover:text-red-400"
              >
                Delete
              </button>
            )}
          </div>
        </div>
        <p className="text-xs text-neutral-500">Voice channels</p>
      </div>

      <div className="flex-1 overflow-y-auto px-2 py-2">
        {(error || localError) && (
          <p className="px-2 py-1 text-xs text-red-400">
            {error ?? localError}
          </p>
        )}
        {channels.length === 0 && !error && (
          <p className="px-2 py-2 text-xs text-neutral-500">
            No voice channels yet.
          </p>
        )}
        {channels.map((channel) => {
          const connectedHere =
            activeChannelId === channel.id &&
            voiceConnectionState !== "disconnected";
          return (
            <div
              key={channel.id}
              className="group mb-1 rounded-md hover:bg-neutral-900"
            >
              <div className="flex items-center justify-between px-2 py-1.5">
                <button
                  onClick={() => void handleJoin(channel)}
                  disabled={connectedHere}
                  className="flex min-w-0 flex-1 items-center gap-1.5 text-left text-sm disabled:cursor-default"
                >
                  <span className="text-neutral-500">#</span>
                  <span className="truncate">{channel.name}</span>
                  <span className="text-xs text-neutral-500">
                    ({channel.member_count}/{channel.max_participants})
                  </span>
                </button>
                {isOwner && (
                  <button
                    onClick={() => void handleDeleteChannel(channel.id)}
                    title="Delete channel"
                    className="text-xs text-neutral-600 opacity-0 hover:text-red-400 group-hover:opacity-100"
                  >
                    ✕
                  </button>
                )}
              </div>
              {connectedHere && (
                <p className="px-2 pb-1 text-[10px] uppercase tracking-wide text-indigo-400">
                  {voiceConnectionState === "connecting"
                    ? "Connecting…"
                    : "Connected"}
                </p>
              )}
              {channel.members.map((member) => (
                <MemberRow
                  key={member.user_id}
                  member={member}
                  isOwner={isOwner}
                  isSelf={member.user_id === userId}
                  onKick={() => void handleKick(channel.id, member.user_id)}
                />
              ))}
            </div>
          );
        })}
      </div>

      {isOwner && (
        <form
          onSubmit={(e) => void handleCreateChannel(e)}
          className="flex gap-2 border-t border-neutral-800 p-3"
        >
          <input
            value={newChannelName}
            onChange={(e) => setNewChannelName(e.target.value)}
            placeholder="New channel name"
            className="flex-1 rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-xs"
          />
          <button
            type="submit"
            disabled={!newChannelName.trim()}
            className="rounded-md bg-indigo-600 px-3 py-1 text-xs font-medium hover:bg-indigo-500 disabled:opacity-50"
          >
            Add
          </button>
        </form>
      )}
    </div>
  );
}
