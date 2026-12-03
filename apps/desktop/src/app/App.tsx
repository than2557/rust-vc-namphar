import { useEffect } from "react";
import { AuthScreen } from "../features/auth/AuthScreen";
import { HomeScreen } from "../features/chat/HomeScreen";
import { useAuthStore } from "../stores/authStore";

export function App() {
  const status = useAuthStore((s) => s.status);
  const bootstrap = useAuthStore((s) => s.bootstrap);

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  if (status === "bootstrapping") {
    return (
      <div className="flex min-h-screen items-center justify-center bg-neutral-950 text-neutral-400">
        Loading…
      </div>
    );
  }

  return status === "authenticated" ? <HomeScreen /> : <AuthScreen />;
}
