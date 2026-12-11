import { useEffect, useState } from "react";
import * as api from "../services/api";

interface AvatarProps {
  avatarUrl: string | null;
  displayName: string;
  accessToken: string;
  size?: number;
}

/// Avatar downloads require an `Authorization` header (see
/// `api.fetchAvatarBlob`), so a plain `<img src>` can't address one
/// directly — mirrors `MessageThread.tsx`'s `AttachmentView` image-preview
/// case: fetch the blob, point the element at the resulting object URL.
/// Falls back to the display name's first letter while loading, on
/// failure, or when there's no avatar set at all.
export function Avatar({ avatarUrl, displayName, accessToken, size = 32 }: AvatarProps) {
  const [imageUrl, setImageUrl] = useState<string | null>(null);

  useEffect(() => {
    // Doesn't reset `imageUrl` to null when `avatarUrl` goes from set to
    // unset — there's no "remove avatar" feature yet, so a mounted instance
    // never actually sees that transition for the same user.
    if (!avatarUrl) return;
    let objectUrl: string | null = null;
    let cancelled = false;
    api
      .fetchAvatarBlob(accessToken, avatarUrl)
      .then((blob) => {
        if (cancelled) return;
        objectUrl = URL.createObjectURL(blob);
        setImageUrl(objectUrl);
      })
      .catch(() => {
        // Fall back to the initial-letter placeholder below.
      });
    return () => {
      cancelled = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [avatarUrl, accessToken]);

  const style = { width: size, height: size, fontSize: size * 0.45 };

  if (imageUrl) {
    return (
      <img
        src={imageUrl}
        alt={displayName}
        style={style}
        className="shrink-0 rounded-full object-cover"
      />
    );
  }

  return (
    <div
      style={style}
      className="flex shrink-0 items-center justify-center rounded-full bg-indigo-600 font-semibold uppercase"
    >
      {displayName.charAt(0) || "?"}
    </div>
  );
}
