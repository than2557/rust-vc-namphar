import { create } from "zustand";
import * as api from "../services/api";
import { clearRefreshToken, loadRefreshToken, saveRefreshToken } from "../services/secureStorage";
import type { RegisterRequest, UpdateCurrentUserRequest, UserDto } from "../types/auth";

type Status = "bootstrapping" | "authenticated" | "unauthenticated";

interface AuthState {
  status: Status;
  user: UserDto | null;
  accessToken: string | null;
  error: string | null;
  bootstrap: () => Promise<void>;
  login: (usernameOrEmail: string, password: string) => Promise<void>;
  register: (data: RegisterRequest) => Promise<void>;
  logout: (allDevices?: boolean) => Promise<void>;
  clearError: () => void;
  updateProfile: (update: UpdateCurrentUserRequest) => Promise<void>;
  uploadAvatar: (file: File) => Promise<void>;
}

function detectPlatform(): string {
  const ua = navigator.userAgent;
  if (ua.includes("Windows")) return "windows";
  if (ua.includes("Linux")) return "linux";
  return "other";
}

export const useAuthStore = create<AuthState>((set, get) => ({
  status: "bootstrapping",
  user: null,
  accessToken: null,
  error: null,

  clearError: () => set({ error: null }),

  bootstrap: async () => {
    const storedRefreshToken = await loadRefreshToken();
    if (!storedRefreshToken) {
      set({ status: "unauthenticated" });
      return;
    }
    try {
      const response = await api.refresh(storedRefreshToken);
      await saveRefreshToken(response.refresh_token);
      set({ status: "authenticated", user: response.user, accessToken: response.access_token });
    } catch {
      await clearRefreshToken();
      set({ status: "unauthenticated" });
    }
  },

  login: async (usernameOrEmail, password) => {
    set({ error: null });
    try {
      const response = await api.login({
        username_or_email: usernameOrEmail,
        password,
        device_name: `${navigator.platform || "Desktop"}`,
        platform: detectPlatform(),
      });
      await saveRefreshToken(response.refresh_token);
      set({ status: "authenticated", user: response.user, accessToken: response.access_token });
    } catch (err) {
      set({ error: err instanceof Error ? err.message : "Login failed" });
      throw err;
    }
  },

  register: async (data) => {
    set({ error: null });
    try {
      await api.register(data);
      await get().login(data.username, data.password);
    } catch (err) {
      set({ error: err instanceof Error ? err.message : "Registration failed" });
      throw err;
    }
  },

  logout: async (allDevices = false) => {
    const { accessToken } = get();
    try {
      if (accessToken) {
        await api.logout(accessToken, allDevices);
      }
    } finally {
      await clearRefreshToken();
      set({ status: "unauthenticated", user: null, accessToken: null });
    }
  },

  updateProfile: async (update) => {
    const { accessToken } = get();
    if (!accessToken) return;
    const user = await api.updateCurrentUser(accessToken, update);
    set({ user });
  },

  uploadAvatar: async (file) => {
    const { accessToken } = get();
    if (!accessToken) return;
    const user = await api.uploadAvatar(accessToken, file);
    set({ user });
  },
}));
