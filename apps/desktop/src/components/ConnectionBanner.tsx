import type { ConnectionStatus } from "../services/realtime";

interface ConnectionBannerProps {
  status: ConnectionStatus;
}

/// Clear, always-visible feedback for a backend restart or network blip
/// (`docs/roadmap.md` Phase 6's network-failure testing) — without this,
/// a dropped `/ws` connection degraded silently: live updates (new
/// messages, calls, typing) just stopped arriving with no indication why.
/// Renders nothing once the connection is open, so the normal case stays
/// unchanged.
export function ConnectionBanner({ status }: ConnectionBannerProps) {
  if (status === "open") return null;

  return (
    <div
      role="status"
      className="flex items-center justify-center gap-2 border-b border-amber-900/50 bg-amber-950/60 px-3 py-1.5 text-xs text-amber-300"
    >
      <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-amber-400" />
      Reconnecting to server…
    </div>
  );
}
