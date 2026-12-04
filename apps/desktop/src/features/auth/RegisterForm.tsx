import { useState } from "react";
import { useAuthStore } from "../../stores/authStore";

export function RegisterForm({ onSwitchToLogin }: { onSwitchToLogin: () => void }) {
  const register = useAuthStore((s) => s.register);
  const error = useAuthStore((s) => s.error);
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setSubmitting(true);
    try {
      await register({ username, email, password, display_name: displayName });
    } catch {
      // error is surfaced via the store's `error` field
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <form onSubmit={handleSubmit} className="flex w-full max-w-sm flex-col gap-4">
      <h1 className="text-2xl font-semibold text-neutral-50">Create your Namphar VC account</h1>

      <label className="flex flex-col gap-1 text-sm text-neutral-300">
        Display name
        <input
          className="rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-neutral-100 outline-none focus:border-indigo-500"
          value={displayName}
          onChange={(e) => setDisplayName(e.target.value)}
          required
        />
      </label>

      <label className="flex flex-col gap-1 text-sm text-neutral-300">
        Username
        <input
          className="rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-neutral-100 outline-none focus:border-indigo-500"
          value={username}
          onChange={(e) => setUsername(e.target.value)}
          autoComplete="username"
          minLength={3}
          required
        />
      </label>

      <label className="flex flex-col gap-1 text-sm text-neutral-300">
        Email
        <input
          type="email"
          className="rounded-md border border-neutral-700 bg-neutral-900 px-3 py-2 text-neutral-100 outline-none focus:border-indigo-500"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          autoComplete="email"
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
          autoComplete="new-password"
          minLength={8}
          required
        />
      </label>

      {error && <p className="text-sm text-red-400">{error}</p>}

      <button
        type="submit"
        disabled={submitting}
        className="rounded-md bg-indigo-600 px-3 py-2 font-medium text-white transition hover:bg-indigo-500 disabled:opacity-50"
      >
        {submitting ? "Creating account…" : "Create account"}
      </button>

      <p className="text-sm text-neutral-400">
        Already have an account?{" "}
        <button type="button" onClick={onSwitchToLogin} className="text-indigo-400 hover:underline">
          Log in
        </button>
      </p>
    </form>
  );
}
