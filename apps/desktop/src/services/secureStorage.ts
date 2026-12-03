// Thin wrapper around the Tauri `secure_storage` commands (src-tauri/src/commands/secure_storage.rs),
// which persist credentials in the OS keychain (Windows Credential Manager /
// Linux Secret Service) via the `keyring` crate. The refresh token must
// never be stored in localStorage/sessionStorage - only here.

import { invoke } from "@tauri-apps/api/core";

const REFRESH_TOKEN_KEY = "refresh_token";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function saveRefreshToken(token: string): Promise<void> {
  if (!isTauriRuntime()) {
    console.warn("Not running inside Tauri; refresh token will not be persisted securely.");
    return;
  }
  await invoke("store_secret", { key: REFRESH_TOKEN_KEY, value: token });
}

export async function loadRefreshToken(): Promise<string | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return invoke<string | null>("load_secret", { key: REFRESH_TOKEN_KEY });
}

export async function clearRefreshToken(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("delete_secret", { key: REFRESH_TOKEN_KEY });
}
