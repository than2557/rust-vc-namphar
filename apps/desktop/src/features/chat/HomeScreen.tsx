import { useAuthStore } from "../../stores/authStore";

// Placeholder authenticated shell. The full Discord-style layout (left nav,
// conversation sidebar, message timeline, right sidebar - see
// docs/architecture/overview.md section 9) is built in Phase 2 once
// conversations and messages exist to display.
export function HomeScreen() {
  const user = useAuthStore((s) => s.user);
  const logout = useAuthStore((s) => s.logout);

  return (
    <div className="flex min-h-screen flex-col items-center justify-center gap-4 bg-neutral-950 text-neutral-100">
      <p className="text-lg">
        Welcome back, <span className="font-semibold">{user?.display_name}</span>
      </p>
      <p className="text-sm text-neutral-400">@{user?.username}</p>
      <button
        onClick={() => void logout()}
        className="rounded-md border border-neutral-700 px-3 py-2 text-sm hover:bg-neutral-900"
      >
        Log out
      </button>
    </div>
  );
}
