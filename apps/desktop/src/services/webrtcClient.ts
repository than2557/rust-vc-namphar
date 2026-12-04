// Thin wrapper around RTCPeerConnection for 1:1 calls
// (docs/architecture/voice-architecture.md §1). The backend never touches
// media — this talks ICE/SDP only, relayed opaquely over the existing /ws
// connection by the caller.

import type { IceServerDto } from "../types/voice";

export interface WebrtcCallClientOptions {
  /** Forces ICE to only use TURN relay candidates — used to deliberately
   * exercise the Coturn relay path in testing, per
   * docs/roadmap.md's Phase 3 acceptance criteria. Never set in production. */
  forceRelay?: boolean;
}

export class WebrtcCallClient {
  private pc: RTCPeerConnection;
  private localStream: MediaStream | null = null;
  private pendingRemoteCandidates: RTCIceCandidateInit[] = [];
  private remoteDescriptionSet = false;

  onIceCandidate: ((candidate: RTCIceCandidateInit) => void) | null = null;
  onRemoteStream: ((stream: MediaStream) => void) | null = null;
  onConnectionStateChange: ((state: RTCPeerConnectionState) => void) | null = null;

  constructor(iceServers: IceServerDto[], opts: WebrtcCallClientOptions = {}) {
    this.pc = new RTCPeerConnection({
      iceServers: iceServers as RTCIceServer[],
      iceTransportPolicy: opts.forceRelay ? "relay" : "all",
    });

    this.pc.addEventListener("icecandidate", (event) => {
      if (event.candidate) {
        this.onIceCandidate?.(event.candidate.toJSON());
      }
    });
    this.pc.addEventListener("track", (event) => {
      if (event.streams[0]) {
        this.onRemoteStream?.(event.streams[0]);
      }
    });
    this.pc.addEventListener("connectionstatechange", () => {
      this.onConnectionStateChange?.(this.pc.connectionState);
    });
  }

  /** Captures the local microphone and attaches it to the connection. Must
   * be called before createOffer/createAnswer. */
  async start(): Promise<void> {
    this.localStream = await navigator.mediaDevices.getUserMedia({ audio: true });
    for (const track of this.localStream.getAudioTracks()) {
      this.pc.addTrack(track, this.localStream);
    }
  }

  async createOffer(): Promise<RTCSessionDescriptionInit> {
    const offer = await this.pc.createOffer();
    await this.pc.setLocalDescription(offer);
    return offer;
  }

  async createAnswer(offer: RTCSessionDescriptionInit): Promise<RTCSessionDescriptionInit> {
    await this.pc.setRemoteDescription(offer);
    this.remoteDescriptionSet = true;
    await this.flushPendingCandidates();
    const answer = await this.pc.createAnswer();
    await this.pc.setLocalDescription(answer);
    return answer;
  }

  async acceptAnswer(answer: RTCSessionDescriptionInit): Promise<void> {
    await this.pc.setRemoteDescription(answer);
    this.remoteDescriptionSet = true;
    await this.flushPendingCandidates();
  }

  async addIceCandidate(candidate: RTCIceCandidateInit): Promise<void> {
    if (!this.remoteDescriptionSet) {
      this.pendingRemoteCandidates.push(candidate);
      return;
    }
    await this.pc.addIceCandidate(candidate);
  }

  setMuted(muted: boolean): void {
    this.localStream?.getAudioTracks().forEach((track) => {
      track.enabled = !muted;
    });
  }

  get connectionState(): RTCPeerConnectionState {
    return this.pc.connectionState;
  }

  close(): void {
    this.localStream?.getTracks().forEach((track) => track.stop());
    this.pc.close();
  }

  private async flushPendingCandidates(): Promise<void> {
    const queued = this.pendingRemoteCandidates;
    this.pendingRemoteCandidates = [];
    for (const candidate of queued) {
      await this.pc.addIceCandidate(candidate);
    }
  }
}
