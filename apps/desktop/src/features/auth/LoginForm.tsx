import { useState } from "react";
import { useAuthStore } from "../../stores/authStore";

export function LoginForm({ onSwitchToRegister }: { onSwitchToRegister: () => void }) {
  const login = useAuthStore((s) => s.login);
  const error = useAuthStore((s) => s.error);
  const [usernameOrEmail, setUsernameOrEmail] = useState("");
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setSubmitting(true);
    try {
      await login(usernameOrEmail, password);
    } catch {
      // error is surfaced via the store's `error` field
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <form onSubmit={handleSubmit} className="flex w-full max-w-sm flex-col gap-4">
      <h1 className="text-2xl font-semibold text-neutral-50">Log in to Namphar VC</h1>

      <label className="flex flex-col gap-1 text-sm text-neutral-300">
        Username or email
        <input
          className="rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-neutral-100 outline-none focus:border-indigo-500"
          value={usernameOrEmail}
          onChange={(e) => setUsernameOrEmail(e.target.value)}
          autoComplete="username"
          required
        />
      </label>

      <label className="flex flex-col gap-1 text-sm text-neutral-300">
        Password
        <input
          type="password"
          className="rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-neutral-100 outline-none focus:border-indigo-500"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          autoComplete="current-password"
          required
        />
      </label>

      {error && <p className="text-sm text-red-400">{error}</p>}

      <button
        type="submit"
        disabled={submitting}
        className="rounded-md bg-indigo-600 px-3 py-2 font-medium text-white transition hover:bg-indigo-500 disabled:opacity-50"
      >
        {submitting ? "Logging in…" : "Log in"}
      </button>

      <p className="text-sm text-neutral-400">
        Don&apos;t have an account?{" "}
        <button type="button" onClick={onSwitchToRegister} className="text-indigo-400 hover:underline">
          Register
        </button>
      </p>
    </form>
  );
}
