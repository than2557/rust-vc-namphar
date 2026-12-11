import { useState } from "react";
import { LoginForm } from "./LoginForm";
import { RegisterForm } from "./RegisterForm";

export function AuthScreen({ onChangeServer }: { onChangeServer?: () => void }) {
  const [mode, setMode] = useState<"login" | "register">("login");

  return (
    <div className="flex h-full w-full flex-col items-center justify-center gap-4 overflow-y-auto bg-neutral-950 p-6">
      {mode === "login" ? (
        <LoginForm onSwitchToRegister={() => setMode("register")} />
      ) : (
        <RegisterForm onSwitchToLogin={() => setMode("login")} />
      )}

      {onChangeServer && (
        <button
          type="button"
          onClick={onChangeServer}
          className="text-xs text-neutral-500 hover:text-neutral-300 hover:underline"
        >
          Not your server? Connect to a different one
        </button>
      )}
    </div>
  );
}
