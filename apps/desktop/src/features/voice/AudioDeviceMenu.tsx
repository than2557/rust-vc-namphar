import { useEffect, useState } from "react";
import { useServerStore } from "../../stores/serverStore";

export function AudioDeviceMenu({ onClose }: { onClose: () => void }) {
  const audioInputDeviceId = useServerStore((s) => s.audioInputDeviceId);
  const audioOutputDeviceId = useServerStore((s) => s.audioOutputDeviceId);
  const switchAudioDevice = useServerStore((s) => s.switchAudioDevice);

  const [inputs, setInputs] = useState<MediaDeviceInfo[]>([]);
  const [outputs, setOutputs] = useState<MediaDeviceInfo[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    navigator.mediaDevices
      .enumerateDevices()
      .then((devices) => {
        setInputs(devices.filter((d) => d.kind === "audioinput"));
        setOutputs(devices.filter((d) => d.kind === "audiooutput"));
      })
      .catch(() => setError("Could not list audio devices"));
  }, []);

  return (
    <div className="absolute right-0 top-full z-40 mt-1 w-64 rounded-md border border-neutral-700 bg-neutral-900 p-3 shadow-xl">
      <div className="flex items-center justify-between">
        <p className="text-xs font-medium text-neutral-400">Audio devices</p>
        <button onClick={onClose} className="text-xs text-neutral-500 hover:text-neutral-300">
          ✕
        </button>
      </div>
      {error && <p className="mt-1 text-xs text-red-400">{error}</p>}
      <label className="mt-2 flex flex-col gap-1 text-xs text-neutral-400">
        Microphone
        <select
          value={audioInputDeviceId ?? ""}
          onChange={(e) => void switchAudioDevice("audioinput", e.target.value)}
          className="rounded-md border border-neutral-700 bg-neutral-950 px-2 py-1 text-xs text-neutral-100"
        >
          <option value="" disabled>
            Select a microphone
          </option>
          {inputs.map((d) => (
            <option key={d.deviceId} value={d.deviceId}>
              {d.label || "Microphone"}
            </option>
          ))}
        </select>
      </label>
      <label className="mt-2 flex flex-col gap-1 text-xs text-neutral-400">
        Speaker
        <select
          value={audioOutputDeviceId ?? ""}
          onChange={(e) => void switchAudioDevice("audiooutput", e.target.value)}
          className="rounded-md border border-neutral-700 bg-neutral-950 px-2 py-1 text-xs text-neutral-100"
        >
          <option value="" disabled>
            Select a speaker
          </option>
          {outputs.map((d) => (
            <option key={d.deviceId} value={d.deviceId}>
              {d.label || "Speaker"}
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}
