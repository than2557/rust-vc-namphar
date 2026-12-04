import { useEffect, useRef } from "react";
import { useAuthStore } from "../../stores/authStore";
import { useCallStore } from "../../stores/callStore";

export function CallOverlay() {
  const accessToken = useAuthStore((s) => s.accessToken);

  const phase = useCallStore((s) => s.phase);
  const peer = useCallStore((s) => s.peer);
  const isMuted = useCallStore((s) => s.isMuted);
  const connectionState = useCallStore((s) => s.connectionState);
  const remoteStream = useCallStore((s) => s.remoteStream);
  const error = useCallStore((s) => s.error);

  const acceptIncoming = useCallStore((s) => s.acceptIncoming);
  const rejectIncoming = useCallStore((s) => s.rejectIncoming);
  const hangUp = useCallStore((s) => s.hangUp);
  const toggleMute = useCallStore((s) => s.toggleMute);

  const audioRef = useRef<HTMLAudioElement | null>(null);

  useEffect(() => {
    if (audioRef.current) {
      audioRef.current.srcObject = remoteStream;
    }
  }, [remoteStream]);

  if (phase === "idle") {
    return null;
  }

  return (
    <div className="fixed inset-x-0 top-0 z-50 flex justify-center p-4">
      <audio ref={audioRef} autoPlay />
      <div className="w-full max-w-sm rounded-xl border border-neutral-700 bg-neutral-900 p-4 shadow-xl">
        {phase === "incoming" && (
          <>
            <p className="text-sm text-neutral-400">Incoming call</p>
            <p className="mt-1 text-lg font-semibold">{peer?.displayName}</p>
            <div className="mt-4 flex gap-2">
              <button
                onClick={() => accessToken && void acceptIncoming(accessToken)}
                className="flex-1 rounded-md bg-emerald-600 px-3 py-2 text-sm font-medium hover:bg-emerald-500"
              >
                Accept
              </button>
              <button
                onClick={() => accessToken && void rejectIncoming(accessToken)}
                className="flex-1 rounded-md bg-red-600 px-3 py-2 text-sm font-medium hover:bg-red-500"
              >
                Decline
              </button>
            </div>
          </>
        )}

        {phase === "outgoing" && (
          <>
            <p className="text-sm text-neutral-400">Calling…</p>
            <p className="mt-1 text-lg font-semibold">{peer?.displayName}</p>
            <button
              onClick={() => accessToken && void hangUp(accessToken)}
              className="mt-4 w-full rounded-md bg-red-600 px-3 py-2 text-sm font-medium hover:bg-red-500"
            >
              Cancel
            </button>
          </>
        )}

        {phase === "active" && (
          <>
            <p className="text-sm text-neutral-400">
              {connectionState === "connected" ? "Connected" : "Connecting…"}
            </p>
            <p className="mt-1 text-lg font-semibold">{peer?.displayName}</p>
            <div className="mt-4 flex gap-2">
              <button
                onClick={toggleMute}
                className="flex-1 rounded-md border border-neutral-700 px-3 py-2 text-sm hover:bg-neutral-800"
              >
                {isMuted ? "Unmute" : "Mute"}
              </button>
              <button
                onClick={() => accessToken && void hangUp(accessToken)}
                className="flex-1 rounded-md bg-red-600 px-3 py-2 text-sm font-medium hover:bg-red-500"
              >
                Hang up
              </button>
            </div>
          </>
        )}

        {error && <p className="mt-2 text-xs text-red-400">{error}</p>}
      </div>
    </div>
  );
}
