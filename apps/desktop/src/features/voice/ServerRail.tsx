import { useState } from "react";
import { useAuthStore } from "../../stores/authStore";
import { useServerStore } from "../../stores/serverStore";

export type RailView = "dm" | { serverId: string };

interface ServerRailProps {
  view: RailView;
  onSelectDm: () => void;
  onSelectServer: (serverId: string) => void;
}

function initial(name: string): string {
  return name.trim().charAt(0).toUpperCase() || "?";
}

// There's no invite-link/discovery system in Phase 4 (deliberate scope cut,
// documented in docs/api/rest-api.md and docs/roadmap.md) — joining a server
// you don't already belong to means pasting its server_id here.
export function ServerRail({
  view,
  onSelectDm,
  onSelectServer,
}: ServerRailProps) {
  const accessToken = useAuthStore((s) => s.accessToken);
  const servers = useServerStore((s) => s.servers);
  const createServer = useServerStore((s) => s.createServer);
  const joinServer = useServerStore((s) => s.joinServer);

  const [showCreate, setShowCreate] = useState(false);
  const [showJoin, setShowJoin] = useState(false);
  const [name, setName] = useState("");
  const [joinId, setJoinId] = useState("");
  const [error, setError] = useState<string | null>(null);

  async function handleCreate(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !name.trim()) return;
    setError(null);
    try {
      const server = await createServer(accessToken, name.trim());
      setName("");
      setShowCreate(false);
      onSelectServer(server.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not create server");
    }
  }

  async function handleJoin(e: React.FormEvent) {
    e.preventDefault();
    if (!accessToken || !joinId.trim()) return;
    setError(null);
    try {
      const serverId = joinId.trim();
      await joinServer(accessToken, serverId);
      setJoinId("");
      setShowJoin(false);
      onSelectServer(serverId);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not join server");
    }
  }

  return (
    <nav className="flex w-16 flex-col items-center gap-2 border-r border-neutral-800 bg-neutral-950 py-3">
      <button
        onClick={onSelectDm}
        title="Direct messages"
        className={`flex h-11 w-11 items-center justify-center rounded-full text-sm font-semibold hover:bg-neutral-800 ${
          view === "dm" ? "bg-indigo-600" : "bg-neutral-900"
        }`}
      >
        DM
      </button>

      <div className="my-1 h-px w-8 bg-neutral-800" />

      <div className="flex-1 overflow-y-auto">
        {servers.map((server) => (
          <button
            key={server.id}
            onClick={() => onSelectServer(server.id)}
            title={server.name}
            className={`mb-2 flex h-11 w-11 items-center justify-center rounded-full text-sm font-semibold hover:bg-neutral-800 ${
              typeof view === "object" && view.serverId === server.id
                ? "bg-indigo-600"
                : "bg-neutral-900"
            }`}
          >
            {initial(server.name)}
          </button>
        ))}
      </div>

      <button
        onClick={() => {
          setShowCreate((v) => !v);
          setShowJoin(false);
        }}
        title="Create server"
        className="flex h-11 w-11 items-center justify-center rounded-full bg-neutral-900 text-lg hover:bg-neutral-800"
      >
        +
      </button>
      <button
        onClick={() => {
          setShowJoin((v) => !v);
          setShowCreate(false);
        }}
        title="Join server by ID"
        className="flex h-11 w-11 items-center justify-center rounded-full bg-neutral-900 text-xs hover:bg-neutral-800"
      >
        Join
      </button>

      {showCreate && (
        <form
          onSubmit={(e) => void handleCreate(e)}
          className="absolute bottom-3 left-16 z-10 w-56 rounded-md border border-neutral-700 bg-neutral-900 p-3 shadow-xl"
        >
          <input
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Server name"
            className="w-full rounded-md border border-neutral-700 bg-neutral-950 px-2 py-1 text-sm"
          />
          <button
            type="submit"
            className="mt-2 w-full rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500"
          >
            Create
          </button>
        </form>
      )}
      {showJoin && (
        <form
          onSubmit={(e) => void handleJoin(e)}
          className="absolute bottom-3 left-16 z-10 w-64 rounded-md border border-neutral-700 bg-neutral-900 p-3 shadow-xl"
        >
          <input
            autoFocus
            value={joinId}
            onChange={(e) => setJoinId(e.target.value)}
            placeholder="Server ID"
            className="w-full rounded-md border border-neutral-700 bg-neutral-950 px-2 py-1 text-sm"
          />
          <button
            type="submit"
            className="mt-2 w-full rounded-md bg-indigo-600 px-2 py-1 text-xs font-medium hover:bg-indigo-500"
          >
            Join
          </button>
        </form>
      )}
      {error && (
        <p className="absolute bottom-0 left-16 w-56 text-xs text-red-400">
          {error}
        </p>
      )}
    </nav>
  );
}
