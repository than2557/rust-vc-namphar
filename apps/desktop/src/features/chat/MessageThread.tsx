import { useEffect, useRef } from "react";
import type { MessageDto } from "../../types/messaging";

interface MessageThreadProps {
  messages: MessageDto[];
  currentUserId: string;
  hasMore: boolean;
  isTyping: boolean;
  onLoadOlder: () => void;
}

function formatTime(iso: string): string {
  return new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export function MessageThread({ messages, currentUserId, hasMore, isTyping, onLoadOlder }: MessageThreadProps) {
  const bottomRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ block: "end" });
  }, [messages.length]);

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
        return (
          <div key={message.id} className={`flex ${isMine ? "justify-end" : "justify-start"}`}>
            <div
              className={`max-w-[70%] rounded-2xl px-3 py-2 text-sm ${
                isMine ? "bg-indigo-600 text-white" : "bg-neutral-800 text-neutral-100"
              }`}
            >
              <p className="whitespace-pre-wrap break-words">{message.body}</p>
              <p className={`mt-1 text-[10px] ${isMine ? "text-indigo-200" : "text-neutral-500"}`}>
                {formatTime(message.created_at)}
                {message.is_edited && " · edited"}
              </p>
            </div>
          </div>
        );
      })}

      {isTyping && <p className="px-1 text-xs italic text-neutral-500">typing…</p>}
      <div ref={bottomRef} />
    </div>
  );
}
