import { useEffect, useState } from "react";
import { checkForUpdate, installUpdateAndRelaunch } from "../services/updater";

type UpdateState =
  | { status: "idle" }
  | { status: "available"; version: string }
  | { status: "installing" }
  | { status: "error"; message: string };

/// Surfaces a detected update (docs/roadmap.md Phase 7's auto-update
/// requirement) so an already-installed client doesn't need a manual
/// reinstall. Checks once on mount; renders nothing until an update is
/// actually found, and nothing at all outside a real Tauri runtime (see
/// services/updater.ts's isTauriRuntime() guard).
export function UpdateBanner() {
  const [state, setState] = useState<UpdateState>({ status: "idle" });

  useEffect(() => {
    let cancelled = false;
    checkForUpdate()
      .then((update) => {
        if (cancelled || !update) return;
        setState({ status: "available", version: update.version });
      })
      .catch(() => {
        // Offline or no releases published yet - not worth surfacing to
        // the user for a routine background check.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  if (state.status === "idle") return null;

  async function handleInstall() {
    setState({ status: "installing" });
    try {
      await installUpdateAndRelaunch();
    } catch (err) {
      setState({
        status: "error",
        message: err instanceof Error ? err.message : "Update failed",
      });
    }
  }

  return (
    <div
      role="status"
      className="flex items-center justify-center gap-3 border-b border-indigo-900/50 bg-indigo-950/60 px-3 py-1.5 text-xs text-indigo-300"
    >
      {state.status === "available" && (
        <>
          <span>Namphar VC {state.version} is available.</span>
          <button
            onClick={handleInstall}
            className="rounded bg-indigo-600 px-2 py-0.5 font-medium text-white hover:bg-indigo-500"
          >
            Restart &amp; update
          </button>
        </>
      )}
      {state.status === "installing" && <span>Downloading update…</span>}
      {state.status === "error" && (
        <span className="text-red-400">Update failed: {state.message}</span>
      )}
    </div>
  );
}
