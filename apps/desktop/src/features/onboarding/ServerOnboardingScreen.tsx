import { useState } from "react";
import { checkServerHealth, normalizeServerOrigin, setServerOrigin } from "../../services/serverConfig";

export function ServerOnboardingScreen({ onConfigured }: { onConfigured: () => void }) {
  const [input, setInput] = useState("");
  const [status, setStatus] = useState<"idle" | "checking" | "error">("idle");
  const [error, setError] = useState<string | null>(null);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!input.trim()) return;

    setStatus("checking");
    setError(null);
    try {
      const reachable = await checkServerHealth(input);
      if (!reachable) {
        setStatus("error");
        setError("That server didn't respond. Check the address and try again.");
        return;
      }
      setServerOrigin(input);
      onConfigured();
    } catch {
      setStatus("error");
      setError("Couldn't reach that server. Check the address and your network connection.");
    }
  }

  return (
    <div className="flex h-full w-full items-center justify-center overflow-y-auto bg-neutral-950 p-6">
      <form onSubmit={handleSubmit} className="flex w-full max-w-sm flex-col gap-4">
        <div>
          <h1 className="text-2xl font-semibold text-neutral-50">Connect to a server</h1>
          <p className="mt-1 text-sm text-neutral-400">
            Namphar VC isn&apos;t tied to one server. Enter the address of the deployment you&apos;d
            like to connect to — your own self-hosted instance, or one your team gave you.
          </p>
        </div>

        <label className="flex flex-col gap-1 text-sm text-neutral-300">
          Server address
          <input
            className="rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-neutral-100 outline-none focus:border-indigo-500"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder="vc.example.com"
            autoComplete="off"
            autoFocus
            required
          />
        </label>

        {normalizeServerOrigin(input || "") && input.trim() && (
          <p className="text-xs text-neutral-500">Will connect to {normalizeServerOrigin(input)}</p>
        )}

        {error && <p className="text-sm text-red-400">{error}</p>}

        <button
          type="submit"
          disabled={status === "checking"}
          className="rounded-md bg-indigo-600 px-3 py-2 font-medium text-white transition hover:bg-indigo-500 disabled:opacity-50"
        >
          {status === "checking" ? "Checking…" : "Continue"}
        </button>
      </form>
    </div>
  );
}
