// Mode B (hosted/private cloud) requires the server to be configurable
// without rebuilding the client; this reads the active server's API URL
// from localStorage (set by ServerOnboardingScreen), falling back to the
// build-time default only for local self-hosted development
// (VITE_DEFAULT_API_URL, set in .env.development - not loaded into a
// production build, so a real installed client always onboards).

const STORAGE_KEY = "namphar-vc.server.apiUrl";

const BUILD_DEFAULT_API_URL = import.meta.env.VITE_DEFAULT_API_URL as string | undefined;

export function getApiBaseUrl(): string {
  return localStorage.getItem(STORAGE_KEY) ?? BUILD_DEFAULT_API_URL ?? "http://localhost:8080/api/v1";
}

export function setApiBaseUrl(url: string): void {
  localStorage.setItem(STORAGE_KEY, url);
}

export function clearConfiguredServer(): void {
  localStorage.removeItem(STORAGE_KEY);
}

export function hasConfiguredServer(): boolean {
  return localStorage.getItem(STORAGE_KEY) !== null || BUILD_DEFAULT_API_URL !== undefined;
}

// Accepts what a user would naturally type - a bare host, with or without a
// scheme, with or without a trailing slash - and normalizes it to the
// `.../api/v1` base this app's services expect.
export function normalizeServerOrigin(input: string): string {
  let origin = input.trim().replace(/\/+$/, "");
  if (!/^https?:\/\//i.test(origin)) {
    origin = `https://${origin}`;
  }
  return origin;
}

export function setServerOrigin(origin: string): void {
  setApiBaseUrl(`${normalizeServerOrigin(origin)}/api/v1`);
}

export async function checkServerHealth(origin: string): Promise<boolean> {
  const response = await fetch(`${normalizeServerOrigin(origin)}/health`);
  return response.ok;
}
