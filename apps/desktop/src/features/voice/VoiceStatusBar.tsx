import { useAuthStore } from "../../stores/authStore";
import { useServerStore } from "../../stores/serverStore";

// Mounted once at the root of the authenticated app (like `CallOverlay`) so
// it stays visible across the DM/server view switch — joining a voice
// channel doesn't require staying on that server's screen.
export function VoiceStatusBar() {
  const accessToken = useAuthStore((s) => s.accessToken);

  const activeChannelId = useServerStore((s) => s.activeChannelId);
  const voiceConnectionState = useServerStore((s) => s.voiceConnectionState);
  const isMuted = useServerStore((s) => s.isMuted);
  const isSpeaking = useServerStore((s) => s.isSpeaking);
  const servers = useServerStore((s) => s.servers);
  const channelsByServer = useServerStore((s) => s.channelsByServer);

  const toggleMute = useServerStore((s) => s.toggleMute);
  const leaveVoiceChannel = useServerStore((s) => s.leaveVoiceChannel);

  if (!activeChannelId || voiceConnectionState === "disconnected") {
    return null;
  }

  let channelName = "voice channel";
  let serverName = "";
  for (const server of servers) {
    const channel = channelsByServer[server.id]?.find(
      (c) => c.id === activeChannelId,
    );
    if (channel) {
      channelName = channel.name;
      serverName = server.name;
      break;
    }
  }

  return (
    <div className="fixed bottom-3 left-3 z-40 flex w-72 items-center gap-2 rounded-lg border border-neutral-700 bg-neutral-900 px-3 py-2 shadow-xl">
      <span
        className={`h-2 w-2 flex-shrink-0 rounded-full ${
          voiceConnectionState === "connecting"
            ? "bg-amber-400"
            : isSpeaking
              ? "bg-emerald-400"
              : "bg-neutral-600"
        }`}
      />
      <div className="min-w-0 flex-1">
        <p className="truncate text-xs font-medium">
          #{channelName}
          {serverName && (
            <span className="text-neutral-500"> · {serverName}</span>
          )}
        </p>
        <p className="text-[10px] text-neutral-500">
          {voiceConnectionState === "connecting"
            ? "Connecting…"
            : "Voice connected"}
        </p>
      </div>
      <button
        onClick={toggleMute}
        disabled={voiceConnectionState !== "connected"}
        title={isMuted ? "Unmute" : "Mute"}
        className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-800 disabled:opacity-50"
      >
        {isMuted ? "🔇" : "🎤"}
      </button>
      <button
        onClick={() => accessToken && void leaveVoiceChannel(accessToken)}
        title="Disconnect"
        className="rounded-md bg-red-600 px-2 py-1 text-xs font-medium hover:bg-red-500"
      >
        Leave
      </button>
    </div>
  );
}
