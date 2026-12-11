// Thin wrapper around `@tauri-apps/plugin-updater` (docs/roadmap.md Phase 7's
// auto-update requirement). The plugin only exists inside a real Tauri
// runtime - mirrors the isTauriRuntime() guard in secureStorage.ts so this
// is a silent no-op under `npm run dev` in a plain browser.

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export interface AvailableUpdate {
  version: string;
  body: string | null;
}

export async function checkForUpdate(): Promise<AvailableUpdate | null> {
  if (!isTauriRuntime()) return null;
  const { check } = await import("@tauri-apps/plugin-updater");
  const update = await check();
  if (!update) return null;
  return { version: update.version, body: update.body ?? null };
}

// Downloads and installs the update that the last checkForUpdate() found,
// then relaunches the app into the new version. Re-runs check() rather than
// caching the Update object from checkForUpdate(), since that object isn't
// otherwise plain-serializable state we'd want to hold in a store.
export async function installUpdateAndRelaunch(): Promise<void> {
  if (!isTauriRuntime()) return;
  const { check } = await import("@tauri-apps/plugin-updater");
  const { relaunch } = await import("@tauri-apps/plugin-process");
  const update = await check();
  if (!update) return;
  await update.downloadAndInstall();
  await relaunch();
}
