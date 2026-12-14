import { Room, RoomEvent, Track } from "livekit-client";
import { create } from "zustand";
import * as api from "../services/api";
import { useChatStore } from "./chatStore";
import type { WsEnvelope } from "../types/messaging";
import type {
  ServerDeletedPayload,
  ServerDto,
  VoiceChannelCreatedPayload,
  VoiceChannelDeletedPayload,
  VoiceChannelDto,
  VoiceChannelMemberJoinedOrLeftPayload,
  VoiceChannelMemberUpdatedPayload,
} from "../types/voice";

type VoiceConnectionState = "disconnected" | "connecting" | "connected";

interface ServerState {
  servers: ServerDto[];
  channelsByServer: Record<string, VoiceChannelDto[]>;
  activeServerId: string | null;
  activeChannelId: string | null;
  voiceConnectionState: VoiceConnectionState;
  isMuted: boolean;
  isSpeaking: boolean;
  audioInputDeviceId: string | null;
  audioOutputDeviceId: string | null;
  error: string | null;

  loadServers: (accessToken: string) => Promise<void>;
  createServer: (accessToken: string, name: string) => Promise<ServerDto>;
  joinServer: (accessToken: string, serverId: string) => Promise<void>;
  openServer: (accessToken: string, serverId: string) => Promise<void>;
  createChannel: (
    accessToken: string,
    serverId: string,
    name: string,
  ) => Promise<void>;
  deleteChannel: (accessToken: string, channelId: string) => Promise<void>;
  deleteServer: (accessToken: string, serverId: string) => Promise<void>;
  joinVoiceChannel: (accessToken: string, channelId: string) => Promise<void>;
  leaveVoiceChannel: (accessToken: string) => Promise<void>;
  toggleMute: () => void;
  switchAudioDevice: (
    kind: "audioinput" | "audiooutput",
    deviceId: string,
  ) => Promise<void>;
  kickParticipant: (
    accessToken: string,
    channelId: string,
    userId: string,
  ) => Promise<void>;
  handleEnvelope: (envelope: WsEnvelope) => void;
}

// LiveKit `Room` instances and the hidden `<audio>` elements used to play
// remote participants' tracks aren't serializable store state — they're kept
// module-local and torn down from the `RoomEvent.Disconnected` handler
// registered at connect time, which is the single place that resets the
// store's connection state too (covers both an explicit leave and a
// server-initiated kick/drop alike).
let room: Room | null = null;
const remoteAudioEls = new Map<string, HTMLAudioElement>();

function cleanupRoom(): void {
  for (const el of remoteAudioEls.values()) {
    el.remove();
  }
  remoteAudioEls.clear();
  room = null;
}

function sendMemberUpdate(
  channelId: string,
  patch: { is_muted?: boolean; is_speaking?: boolean },
): void {
  useChatStore.getState().realtime?.send({
    event_type: "voice.channel.member_updated",
    room_id: channelId,
    payload: patch,
  });
}

function updateChannel(
  channelsByServer: Record<string, VoiceChannelDto[]>,
  channelId: string,
  update: (channel: VoiceChannelDto) => VoiceChannelDto,
): Record<string, VoiceChannelDto[]> {
  const next: Record<string, VoiceChannelDto[]> = {};
  for (const [serverId, channels] of Object.entries(channelsByServer)) {
    next[serverId] = channels.map((c) => (c.id === channelId ? update(c) : c));
  }
  return next;
}

export const useServerStore = create<ServerState>((set, get) => ({
  servers: [],
  channelsByServer: {},
  activeServerId: null,
  activeChannelId: null,
  voiceConnectionState: "disconnected",
  isMuted: false,
  isSpeaking: false,
  audioInputDeviceId: null,
  audioOutputDeviceId: null,
  error: null,

  loadServers: async (accessToken) => {
    set({ error: null });
    try {
      const response = await api.listServers(accessToken);
      set({ servers: response.data });
    } catch (err) {
      set({
        error: err instanceof Error ? err.message : "Could not load servers",
      });
    }
  },

  createServer: async (accessToken, name) => {
    const server = await api.createServer(accessToken, name);
    set((state) => ({ servers: [...state.servers, server] }));
    return server;
  },

  joinServer: async (accessToken, serverId) => {
    await api.joinServer(accessToken, serverId);
    await get().loadServers(accessToken);
  },

  openServer: async (accessToken, serverId) => {
    set({ activeServerId: serverId, error: null });
    try {
      const data = await api.getServer(accessToken, serverId);
      set((state) => ({
        channelsByServer: {
          ...state.channelsByServer,
          [serverId]: data.channels,
        },
      }));
    } catch (err) {
      set({
        error: err instanceof Error ? err.message : "Could not load server",
      });
    }
  },

  createChannel: async (accessToken, serverId, name) => {
    const created = await api.createChannel(accessToken, serverId, name);
    set((state) => {
      const existing = state.channelsByServer[serverId] ?? [];
      if (existing.some((c) => c.id === created.id)) return {};
      const channel: VoiceChannelDto = {
        id: created.id,
        name: created.name,
        max_participants: created.max_participants,
        member_count: created.member_count,
        members: [],
      };
      return {
        channelsByServer: {
          ...state.channelsByServer,
          [serverId]: [...existing, channel],
        },
      };
    });
  },

  deleteChannel: async (accessToken, channelId) => {
    if (get().activeChannelId === channelId) {
      await get().leaveVoiceChannel(accessToken);
    }
    await api.deleteChannel(accessToken, channelId);
    set((state) => {
      const next: Record<string, VoiceChannelDto[]> = {};
      for (const [serverId, channels] of Object.entries(
        state.channelsByServer,
      )) {
        next[serverId] = channels.filter((c) => c.id !== channelId);
      }
      return { channelsByServer: next };
    });
  },

  deleteServer: async (accessToken, serverId) => {
    const channels = get().channelsByServer[serverId] ?? [];
    if (channels.some((c) => c.id === get().activeChannelId)) {
      await get().leaveVoiceChannel(accessToken);
    }
    await api.deleteServer(accessToken, serverId);
    set((state) => {
      const next: Record<string, VoiceChannelDto[]> = {};
      for (const [sid, cs] of Object.entries(state.channelsByServer)) {
        if (sid !== serverId) next[sid] = cs;
      }
      return {
        servers: state.servers.filter((s) => s.id !== serverId),
        channelsByServer: next,
        activeServerId:
          state.activeServerId === serverId ? null : state.activeServerId,
      };
    });
  },

  joinVoiceChannel: async (accessToken, channelId) => {
    if (get().activeChannelId) {
      await get().leaveVoiceChannel(accessToken);
    }

    set({
      voiceConnectionState: "connecting",
      activeChannelId: channelId,
      error: null,
    });
    try {
      const { token, livekit_ws_url } = await api.mintChannelToken(
        accessToken,
        channelId,
      );

      const { audioInputDeviceId, audioOutputDeviceId } = get();
      const instance = new Room({
        audioCaptureDefaults: audioInputDeviceId
          ? { deviceId: audioInputDeviceId }
          : undefined,
        audioOutput: audioOutputDeviceId
          ? { deviceId: audioOutputDeviceId }
          : undefined,
      });
      room = instance;

      instance.on(
        RoomEvent.TrackSubscribed,
        (track, publication, participant) => {
          if (track.kind !== Track.Kind.Audio) return;
          const el = track.attach();
          el.dataset.participantIdentity = participant.identity;
          document.body.appendChild(el);
          remoteAudioEls.set(
            `${participant.identity}:${publication.trackSid}`,
            el,
          );
        },
      );

      instance.on(
        RoomEvent.TrackUnsubscribed,
        (track, publication, participant) => {
          const key = `${participant.identity}:${publication.trackSid}`;
          const el = remoteAudioEls.get(key);
          if (el) {
            track.detach(el);
            el.remove();
            remoteAudioEls.delete(key);
          }
        },
      );

      instance.on(RoomEvent.ActiveSpeakersChanged, (speakers) => {
        const speakingNow = speakers.some(
          (p) => p.sid === instance.localParticipant.sid,
        );
        const current = get();
        if (current.activeChannelId && current.isSpeaking !== speakingNow) {
          set({ isSpeaking: speakingNow });
          sendMemberUpdate(current.activeChannelId, {
            is_speaking: speakingNow,
          });
        }
      });

      instance.on(RoomEvent.Disconnected, () => {
        // This handler stays attached to `instance` for its whole lifetime,
        // but a fast leave-then-rejoin (observed live: a join failing after
        // the SFU connect already succeeded, immediately retried) replaces
        // module-local `room` with a newer instance before this one's own
        // disconnect confirmation arrives from the server — without this
        // guard it then wipes out the *new* connection's state instead of
        // its own.
        if (room !== instance) return;
        cleanupRoom();
        set({
          activeChannelId: null,
          voiceConnectionState: "disconnected",
          isMuted: false,
          isSpeaking: false,
        });
        // `mint_channel_token` already registered DB membership (implicit
        // join) regardless of whether the SFU session itself stays up — an
        // unexpected drop (network blip, SFU restart) needs the same
        // server-side cleanup an explicit leave gets, or this channel keeps
        // showing the user as present after they're gone. Reproduced live:
        // a WebRTC ICE failure in this environment left a phantom member
        // until this was added.
        void api.leaveChannel(accessToken, channelId).catch(() => {});
      });

      await instance.connect(livekit_ws_url, token);
      await instance.localParticipant.setMicrophoneEnabled(true);

      set({
        voiceConnectionState: "connected",
        isMuted: false,
        isSpeaking: false,
      });
    } catch (err) {
      cleanupRoom();
      set({
        voiceConnectionState: "disconnected",
        activeChannelId: null,
        error:
          err instanceof Error ? err.message : "Could not join voice channel",
      });
      // Same reconciliation as above: the implicit join already landed in
      // the DB even though the SFU connection itself failed.
      void api.leaveChannel(accessToken, channelId).catch(() => {});
    }
  },

  leaveVoiceChannel: async (accessToken) => {
    const channelId = get().activeChannelId;
    await room?.disconnect();
    if (channelId) {
      try {
        await api.leaveChannel(accessToken, channelId);
      } catch {
        // best-effort: may already be gone server-side (e.g. just kicked)
      }
    }
  },

  toggleMute: () => {
    if (!room) return;
    const next = !get().isMuted;
    void room.localParticipant.setMicrophoneEnabled(!next);
    set({ isMuted: next });
    const channelId = get().activeChannelId;
    if (channelId) sendMemberUpdate(channelId, { is_muted: next });
  },

  switchAudioDevice: async (kind, deviceId) => {
    if (!room) return;
    await room.switchActiveDevice(kind, deviceId);
    set(
      kind === "audioinput"
        ? { audioInputDeviceId: deviceId }
        : { audioOutputDeviceId: deviceId },
    );
  },

  kickParticipant: async (accessToken, channelId, userId) => {
    await api.kickParticipant(accessToken, channelId, userId);
  },

  handleEnvelope: (envelope) => {
    switch (envelope.event_type) {
      case "voice.channel.created": {
        const channelId = envelope.room_id;
        const payload = envelope.payload as VoiceChannelCreatedPayload;
        if (!channelId) return;
        set((state) => {
          const existing = state.channelsByServer[payload.server_id];
          if (!existing || existing.some((c) => c.id === channelId)) return {};
          const channel: VoiceChannelDto = {
            id: channelId,
            name: payload.name,
            max_participants: payload.max_participants,
            member_count: 0,
            members: [],
          };
          return {
            channelsByServer: {
              ...state.channelsByServer,
              [payload.server_id]: [...existing, channel],
            },
          };
        });
        break;
      }
      case "voice.channel.deleted": {
        const channelId = envelope.room_id;
        const payload = envelope.payload as VoiceChannelDeletedPayload;
        if (!channelId) return;
        set((state) => {
          const existing = state.channelsByServer[payload.server_id];
          if (!existing) return {};
          return {
            channelsByServer: {
              ...state.channelsByServer,
              [payload.server_id]: existing.filter((c) => c.id !== channelId),
            },
          };
        });
        break;
      }
      case "server.deleted": {
        const payload = envelope.payload as ServerDeletedPayload;
        set((state) => {
          const next: Record<string, VoiceChannelDto[]> = {};
          for (const [sid, cs] of Object.entries(state.channelsByServer)) {
            if (sid !== payload.server_id) next[sid] = cs;
          }
          return {
            servers: state.servers.filter((s) => s.id !== payload.server_id),
            channelsByServer: next,
            activeServerId:
              state.activeServerId === payload.server_id
                ? null
                : state.activeServerId,
          };
        });
        break;
      }
      case "voice.channel.member_joined": {
        const channelId = envelope.room_id;
        const payload =
          envelope.payload as VoiceChannelMemberJoinedOrLeftPayload;
        if (!channelId) return;
        set((state) => ({
          channelsByServer: updateChannel(
            state.channelsByServer,
            channelId,
            (channel) => ({
              ...channel,
              member_count: payload.member_count,
              members: channel.members.some(
                (m) => m.user_id === payload.user_id,
              )
                ? channel.members
                : [
                    ...channel.members,
                    {
                      user_id: payload.user_id,
                      is_muted: false,
                      is_speaking: false,
                    },
                  ],
            }),
          ),
        }));
        break;
      }
      case "voice.channel.member_left": {
        const channelId = envelope.room_id;
        const payload =
          envelope.payload as VoiceChannelMemberJoinedOrLeftPayload;
        if (!channelId) return;
        set((state) => ({
          channelsByServer: updateChannel(
            state.channelsByServer,
            channelId,
            (channel) => ({
              ...channel,
              member_count: payload.member_count,
              members: channel.members.filter(
                (m) => m.user_id !== payload.user_id,
              ),
            }),
          ),
        }));
        break;
      }
      case "voice.channel.member_updated": {
        const channelId = envelope.room_id;
        const payload = envelope.payload as VoiceChannelMemberUpdatedPayload;
        if (!channelId) return;
        set((state) => ({
          channelsByServer: updateChannel(
            state.channelsByServer,
            channelId,
            (channel) => ({
              ...channel,
              members: channel.members.map((m) =>
                m.user_id === payload.user_id
                  ? {
                      ...m,
                      is_muted: payload.is_muted,
                      is_speaking: payload.is_speaking,
                    }
                  : m,
              ),
            }),
          ),
        }));
        break;
      }
      default:
        break;
    }
  },
}));
