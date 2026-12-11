import { useEffect, useState } from "react";
import { AuthScreen } from "../features/auth/AuthScreen";
import { ChatScreen } from "../features/chat/ChatScreen";
import { ServerOnboardingScreen } from "../features/onboarding/ServerOnboardingScreen";
import { UpdateBanner } from "../components/UpdateBanner";
import { clearConfiguredServer, hasConfiguredServer } from "../services/serverConfig";
import { useAuthStore } from "../stores/authStore";

export function App() {
  const status = useAuthStore((s) => s.status);
  const bootstrap = useAuthStore((s) => s.bootstrap);
  const [serverConfigured, setServerConfigured] = useState(hasConfiguredServer);

  useEffect(() => {
    if (serverConfigured) void bootstrap();
  }, [serverConfigured, bootstrap]);

  return (
    <div className="flex h-screen flex-col">
      <UpdateBanner />
      <div className="min-h-0 flex-1">
        {!serverConfigured ? (
          <ServerOnboardingScreen onConfigured={() => setServerConfigured(true)} />
        ) : status === "bootstrapping" ? (
          <div className="flex h-full items-center justify-center bg-neutral-950 text-neutral-400">
            Loading…
          </div>
        ) : status === "authenticated" ? (
          <ChatScreen />
        ) : (
          <AuthScreen
            onChangeServer={() => {
              clearConfiguredServer();
              setServerConfigured(false);
            }}
          />
        )}
      </div>
    </div>
  );
}
