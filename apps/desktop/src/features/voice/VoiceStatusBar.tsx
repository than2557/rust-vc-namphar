import { useState } from "react";
import { useAuthStore } from "../../stores/authStore";
import { useServerStore } from "../../stores/serverStore";
import { AudioDeviceMenu } from "./AudioDeviceMenu";

// Mounted once at the root of the authenticated app (like `CallOverlay`), as
// an in-flow banner rather than a floating overlay — a `fixed` bottom-left
// card used to sit on top of the server rail's +/Join buttons and the
// channel sidebar's "Add" channel form, which both live in that same corner.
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

  const [showDevices, setShowDevices] = useState(false);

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
    <div className="relative flex items-center gap-2 border-b border-neutral-800 bg-neutral-900 px-4 py-1.5">
      <span
        className={`h-2 w-2 flex-shrink-0 rounded-full ${
          voiceConnectionState === "connecting"
            ? "bg-amber-400"
            : isSpeaking
              ? "bg-emerald-400"
              : "bg-neutral-600"
        }`}
      />
      <p className="min-w-0 flex-1 truncate text-xs">
        <span className="font-medium">#{channelName}</span>
        {serverName && <span className="text-neutral-500"> · {serverName}</span>}
        <span className="text-neutral-500">
          {" — "}
          {voiceConnectionState === "connecting"
            ? "Connecting…"
            : "Voice connected"}
        </span>
      </p>
      <button
        onClick={toggleMute}
        disabled={voiceConnectionState !== "connected"}
        title={isMuted ? "Unmute" : "Mute"}
        className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-800 disabled:opacity-50"
      >
        {isMuted ? "🔇" : "🎤"}
      </button>
      <button
        onClick={() => setShowDevices((v) => !v)}
        title="Audio devices"
        className="rounded-md border border-neutral-700 px-2 py-1 text-xs hover:bg-neutral-800"
      >
        🎚️
      </button>
      {showDevices && (
        <AudioDeviceMenu onClose={() => setShowDevices(false)} />
      )}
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
