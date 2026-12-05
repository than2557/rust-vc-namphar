import { useEffect, useRef, useState } from "react";
import * as api from "../../services/api";
import type { AttachmentDto, MessageDto } from "../../types/messaging";

interface MessageThreadProps {
  messages: MessageDto[];
  currentUserId: string;
  accessToken: string;
  hasMore: boolean;
  isTyping: boolean;
  onLoadOlder: () => void;
  onEditMessage: (messageId: string, body: string) => void;
  onDeleteMessage: (messageId: string) => void;
  onAddReaction: (messageId: string, emoji: string) => void;
  onRemoveReaction: (messageId: string, emoji: string) => void;
}

const QUICK_REACTIONS = ["👍", "❤️", "😂", "🎉", "😮", "😢"];

function formatTime(iso: string): string {
  return new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/// Attachment downloads require an `Authorization` header (see
/// `api.fetchAttachmentBlob`), so a plain `<img src>`/`<a href>` can't address
/// one directly — this fetches the blob and points the element at the
/// resulting object URL instead, for both the inline image-preview case and
/// the plain-download-link case.
function AttachmentView({
  attachment,
  accessToken,
}: {
  attachment: AttachmentDto;
  accessToken: string;
}) {
  const isImage = attachment.content_type.startsWith("image/");
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!isImage) return;
    let objectUrl: string | null = null;
    let cancelled = false;
    api
      .fetchAttachmentBlob(accessToken, attachment.id)
      .then((blob) => {
        if (cancelled) return;
        objectUrl = URL.createObjectURL(blob);
        setImageUrl(objectUrl);
      })
      .catch(() => {
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [attachment.id, isImage, accessToken]);

  async function handleDownload() {
    const blob = await api.fetchAttachmentBlob(accessToken, attachment.id);
    const objectUrl = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = objectUrl;
    link.download = attachment.file_name;
    link.click();
    URL.revokeObjectURL(objectUrl);
  }

  if (isImage) {
    if (failed) {
      return <p className="mt-1 text-xs text-red-400">Failed to load image</p>;
    }
    if (!imageUrl) {
      return <p className="mt-1 text-xs text-neutral-400">Loading image…</p>;
    }
    return (
      <img
        src={imageUrl}
        alt={attachment.file_name}
        className="mt-1 max-h-64 max-w-full rounded-lg"
      />
    );
  }

  return (
    <button
      onClick={() => void handleDownload()}
      className="mt-1 flex items-center gap-1 rounded-md border border-neutral-700 bg-neutral-900 px-2 py-1 text-xs hover:bg-neutral-800"
    >
      📎 {attachment.file_name} ({formatSize(attachment.size_bytes)})
    </button>
  );
}

export function MessageThread({
  messages,
  currentUserId,
  accessToken,
  hasMore,
  isTyping,
  onLoadOlder,
  onEditMessage,
  onDeleteMessage,
  onAddReaction,
  onRemoveReaction,
}: MessageThreadProps) {
  const bottomRef = useRef<HTMLDivElement | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [pickerForId, setPickerForId] = useState<string | null>(null);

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

  function toggleReaction(message: MessageDto, emoji: string) {
    const mine = message.reactions.find((r) => r.emoji === emoji)?.me;
    if (mine) {
      onRemoveReaction(message.id, emoji);
    } else {
      onAddReaction(message.id, emoji);
    }
    setPickerForId(null);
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
            <div className={`flex max-w-[70%] flex-col ${isMine ? "items-end" : "items-start"}`}>
              <div
                className={`rounded-2xl px-3 py-2 text-sm ${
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
                      <span className="hidden gap-2 text-[10px] text-indigo-200 group-hover:flex">
                        <button
                          onClick={() => setPickerForId(pickerForId === message.id ? null : message.id)}
                          className="underline"
                        >
                          React
                        </button>
                        {isMine && (
                          <>
                            <button onClick={() => startEdit(message)} className="underline">
                              Edit
                            </button>
                            <button onClick={() => onDeleteMessage(message.id)} className="underline">
                              Delete
                            </button>
                          </>
                        )}
                      </span>
                    </div>
                  </>
                )}
              </div>

              {pickerForId === message.id && (
                <div className="mt-1 flex gap-1 rounded-full border border-neutral-700 bg-neutral-900 px-2 py-1">
                  {QUICK_REACTIONS.map((emoji) => (
                    <button
                      key={emoji}
                      onClick={() => toggleReaction(message, emoji)}
                      className="text-sm hover:scale-125"
                    >
                      {emoji}
                    </button>
                  ))}
                </div>
              )}

              {message.reactions.length > 0 && (
                <div className="mt-1 flex flex-wrap gap-1">
                  {message.reactions.map((reaction) => (
                    <button
                      key={reaction.emoji}
                      onClick={() => toggleReaction(message, reaction.emoji)}
                      className={`rounded-full border px-2 py-0.5 text-xs ${
                        reaction.me
                          ? "border-indigo-400 bg-indigo-950 text-indigo-200"
                          : "border-neutral-700 bg-neutral-900 text-neutral-300"
                      }`}
                    >
                      {reaction.emoji} {reaction.count}
                    </button>
                  ))}
                </div>
              )}

              {message.attachments.map((attachment) => (
                <AttachmentView
                  key={attachment.id}
                  attachment={attachment}
                  accessToken={accessToken}
                />
              ))}
            </div>
          </div>
        );
      })}

      {isTyping && <p className="px-1 text-xs italic text-neutral-500">typing…</p>}
      <div ref={bottomRef} />
    </div>
  );
}
