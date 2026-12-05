import { useEffect, useRef, useState } from "react";
import type { MessageDto } from "../../types/messaging";

interface MessageThreadProps {
  messages: MessageDto[];
  currentUserId: string;
  hasMore: boolean;
  isTyping: boolean;
  onLoadOlder: () => void;
  onEditMessage: (messageId: string, body: string) => void;
  onDeleteMessage: (messageId: string) => void;
}

function formatTime(iso: string): string {
  return new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export function MessageThread({
  messages,
  currentUserId,
  hasMore,
  isTyping,
  onLoadOlder,
  onEditMessage,
  onDeleteMessage,
}: MessageThreadProps) {
  const bottomRef = useRef<HTMLDivElement | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ block: "end" });
  }, [messages.length]);

  function startEdit(message: MessageDto) {
    setEditingId(message.id);
    setDraft(message.body ?? "");
  }

  function cancelEdit() {
    setEditingId(null);
    setDraft("");
  }

  function submitEdit(messageId: string) {
    const body = draft.trim();
    if (body) {
      onEditMessage(messageId, body);
    }
    cancelEdit();
  }

  return (
    <div className="flex flex-1 flex-col gap-2 overflow-y-auto px-4 py-3">
      {hasMore && (
        <button
          onClick={onLoadOlder}
          className="mx-auto rounded-md border border-neutral-700 px-3 py-1 text-xs text-neutral-400 hover:bg-neutral-900"
        >
          Load older messages
        </button>
      )}

      {messages.map((message) => {
        const isMine = message.sender_id === currentUserId;

        if (message.is_deleted) {
          return (
            <div key={message.id} className={`flex ${isMine ? "justify-end" : "justify-start"}`}>
              <div className="max-w-[70%] rounded-2xl border border-dashed border-neutral-700 px-3 py-2 text-sm italic text-neutral-500">
                This message was deleted
              </div>
            </div>
          );
        }

        const isEditing = editingId === message.id;

        return (
          <div key={message.id} className={`flex ${isMine ? "justify-end" : "justify-start"} group`}>
            <div
              className={`max-w-[70%] rounded-2xl px-3 py-2 text-sm ${
                isMine ? "bg-indigo-600 text-white" : "bg-neutral-800 text-neutral-100"
              }`}
            >
              {isEditing ? (
                <div className="flex flex-col gap-1">
                  <input
                    autoFocus
                    value={draft}
                    onChange={(e) => setDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") submitEdit(message.id);
                      if (e.key === "Escape") cancelEdit();
                    }}
                    className="rounded-md bg-black/20 px-2 py-1 text-sm text-white outline-none"
                  />
                  <div className="flex gap-2 text-[10px]">
                    <button onClick={() => submitEdit(message.id)} className="underline">
                      Save
                    </button>
                    <button onClick={cancelEdit} className="underline">
                      Cancel
                    </button>
                  </div>
                </div>
              ) : (
                <>
                  <p className="whitespace-pre-wrap break-words">{message.body}</p>
                  <div className="mt-1 flex items-center gap-2">
                    <p className={`text-[10px] ${isMine ? "text-indigo-200" : "text-neutral-500"}`}>
                      {formatTime(message.created_at)}
                      {message.is_edited && " · edited"}
                    </p>
                    {isMine && (
                      <span className="hidden gap-2 text-[10px] text-indigo-200 group-hover:flex">
                        <button onClick={() => startEdit(message)} className="underline">
                          Edit
                        </button>
                        <button onClick={() => onDeleteMessage(message.id)} className="underline">
                          Delete
                        </button>
                      </span>
                    )}
                  </div>
                </>
              )}
            </div>
          </div>
        );
      })}

      {isTyping && <p className="px-1 text-xs italic text-neutral-500">typing…</p>}
      <div ref={bottomRef} />
    </div>
  );
}
