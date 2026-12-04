// Mode B (hosted/private cloud) requires the server to be configurable
// without rebuilding the client; this reads the active server's API URL
// from localStorage (set by the onboarding screen), falling back to the
// build-time default only for local self-hosted development.

const STORAGE_KEY = "namphar-vc.server.apiUrl";

const DEFAULT_API_URL =
  (import.meta.env.VITE_DEFAULT_API_URL as string | undefined) ?? "http://localhost:8080/api/v1";

export function getApiBaseUrl(): string {
  return localStorage.getItem(STORAGE_KEY) ?? DEFAULT_API_URL;
}

export function setApiBaseUrl(url: string): void {
  localStorage.setItem(STORAGE_KEY, url);
}
