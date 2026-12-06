// SPDX-License-Identifier: MIT OR Apache-2.0
// One WebRTC data channel to one peer, with Noise XX authentication and
// encrypted mesh frames on top. Signaling (Hub or Magic Link) is handled by the
// caller. This class only knows SDP strings and ICE candidates.
import type { Handshake, Identity, Scheduler, Session, Trust } from '../wasm/tpt_family_mesh_wasm';
import type { MeshModule } from './wasm';
import { concat, toHex } from './hex';
import { HEARTBEAT_MS, SYSTEM_CHANNEL } from './channels';

/** Bytes queued above this are refused, so a stuck link cannot grow without bound. */
export const MAX_QUEUED_BYTES = 8 * 1024 * 1024;
/** Stop feeding the data channel above this, and resume when it drains below the low mark. */
const HIGH_WATER = 1024 * 1024;
const LOW_WATER = 256 * 1024;
/** Sealed frames held while awaiting local approval, in bytes. */
const MAX_HELD_BYTES = 1024 * 1024;

/** Wire envelope tags on the data channel. */
export const TAG_HANDSHAKE = 0x01;
export const TAG_TRANSPORT = 0x02;
export const MESH_CHANNEL_LABEL = 'mesh';

export type LinkState =
  | 'connecting'
  | 'handshaking'
  | 'awaiting-approval'
  | 'ready'
  | 'closed'
  | 'failed';

export interface LinkEvents {
  onState(link: PeerLink): void;
  /** The handshake finished with a key that is not yet trusted. */
  onApproval(link: PeerLink, remoteHex: string): void;
  onFrame(link: PeerLink, channelId: number, payload: Uint8Array): void;
  /** Trickle ICE, used in Hub Mode. P2P Mode waits for gathering to finish. */
  onIceCandidate(link: PeerLink, candidate: RTCIceCandidateInit): void;
}

export interface LinkDeps {
  mesh: MeshModule;
  identity: Identity;
  trust: Trust;
  events: LinkEvents;
  rtcConfig?: RTCConfiguration;
  iceTimeoutMs?: number;
}

export class PeerLink {
  state: LinkState = 'connecting';
  remoteHex?: string;
  readonly pc: RTCPeerConnection;
  private dc?: RTCDataChannel;
  private hs?: Handshake;
  private session?: Session;
  private seq = new Uint32Array(16);
  private pendingCandidates: RTCIceCandidateInit[] = [];
  /** Plain frames waiting for the wire. Sealed only when sent, so nonces stay in order. */
  private outbox: Scheduler;
  private queuedBytes = 0;
  private heartbeatSeq = 0;
  private heldInbound: Uint8Array[] = [];
  private heldBytes = 0;
  private heartbeat?: ReturnType<typeof setInterval>;

  constructor(
    readonly id: string,
    readonly initiator: boolean,
    private deps: LinkDeps,
  ) {
    this.outbox = new deps.mesh.Scheduler();
    this.pc = new RTCPeerConnection(deps.rtcConfig ?? {});
    this.pc.onicecandidate = (e) => {
      if (e.candidate) this.deps.events.onIceCandidate(this, e.candidate.toJSON());
    };
    this.pc.onconnectionstatechange = () => {
      if (this.pc.connectionState === 'failed') this.fail(new Error('ICE failed'));
      if (this.pc.connectionState === 'closed') this.setState('closed');
    };
    if (initiator) {
      this.attach(this.pc.createDataChannel(MESH_CHANNEL_LABEL, { ordered: true }));
    } else {
      this.pc.ondatachannel = (e) => this.attach(e.channel);
    }
  }

  // ----- SDP and ICE helpers (signaling is the caller's job) -----

  async createOffer(): Promise<string> {
    const offer = await this.pc.createOffer();
    await this.pc.setLocalDescription(offer);
    return this.pc.localDescription!.sdp;
  }

  async acceptOffer(sdp: string): Promise<string> {
    await this.pc.setRemoteDescription({ type: 'offer', sdp });
    await this.flushPendingCandidates();
    const answer = await this.pc.createAnswer();
    await this.pc.setLocalDescription(answer);
    return this.pc.localDescription!.sdp;
  }

  async acceptAnswer(sdp: string): Promise<void> {
    await this.pc.setRemoteDescription({ type: 'answer', sdp });
    await this.flushPendingCandidates();
  }

  /**
   * Candidates can arrive before the remote description (trickle races), so
   * they are held until it is set.
   */
  async addRemoteCandidate(c: RTCIceCandidateInit): Promise<void> {
    if (!this.pc.remoteDescription) {
      this.pendingCandidates.push(c);
      return;
    }
    await this.pc.addIceCandidate(c);
  }

  private async flushPendingCandidates(): Promise<void> {
    const queued = this.pendingCandidates.splice(0);
    for (const c of queued) await this.pc.addIceCandidate(c);
  }

  /** Resolves when ICE gathering is complete, so the SDP carries every candidate. */
  waitForIceGathering(): Promise<void> {
    const timeout = this.deps.iceTimeoutMs ?? 10_000;
    return new Promise((resolve) => {
      if (this.pc.iceGatheringState === 'complete') return resolve();
      const done = () => {
        if (this.pc.iceGatheringState === 'complete') {
          this.pc.removeEventListener('icegatheringstatechange', done);
          clearTimeout(timer);
          resolve();
        }
      };
      const timer = setTimeout(() => {
        this.pc.removeEventListener('icegatheringstatechange', done);
        resolve();
      }, timeout);
      this.pc.addEventListener('icegatheringstatechange', done);
    });
  }

  localSdp(): string {
    return this.pc.localDescription!.sdp;
  }

  // ----- data channel and handshake -----

  private attach(dc: RTCDataChannel): void {
    this.dc = dc;
    dc.binaryType = 'arraybuffer';
    dc.bufferedAmountLowThreshold = LOW_WATER;
    dc.onbufferedamountlow = () => this.pump();
    dc.onopen = () => this.beginHandshake();
    dc.onmessage = (e) => {
      this.onData(new Uint8Array(e.data as ArrayBuffer)).catch((err) => this.fail(err));
    };
    dc.onclose = () => this.setState('closed');
  }

  private beginHandshake(): void {
    if (this.hs || this.session) return;
    this.setState('handshaking');
    const { mesh, identity } = this.deps;
    this.hs = this.initiator
      ? mesh.Handshake.initiator(identity)
      : mesh.Handshake.responder(identity);
    if (this.initiator) this.sendRaw(TAG_HANDSHAKE, this.hs!.write());
  }

  private async onData(bytes: Uint8Array): Promise<void> {
    if (bytes.length < 1) throw new Error('empty message');
    const tag = bytes[0];
    const body = bytes.subarray(1);
    if (tag === TAG_HANDSHAKE) {
      if (!this.hs) throw new Error('handshake message before channel open');
      this.hs.read(body);
      if (!this.hs.isFinished()) this.sendRaw(TAG_HANDSHAKE, this.hs.write());
      if (this.hs.isFinished()) this.onHandshakeDone();
      return;
    }
    if (tag === TAG_TRANSPORT) {
      if (!this.session) {
        // The peer may finish before we approve it. Hold its sealed frames, in
        // order, and open them only once this side approves. Nothing is delivered
        // to the app before that. The queue is bounded.
        if (this.state !== 'awaiting-approval') throw new Error('transport message before handshake');
        this.heldInbound.push(body.slice());
        this.heldBytes += body.length;
        if (this.heldBytes > MAX_HELD_BYTES) throw new Error('too much data before approval');
        return;
      }
      this.openTransport(body);
      return;
    }
    throw new Error(`unknown envelope tag ${tag}`);
  }

  private onHandshakeDone(): void {
    if (this.session || this.state === 'awaiting-approval') return;
    const remote = this.hs!.remotePublic();
    if (!remote) throw new Error('handshake finished without a remote key');
    this.remoteHex = toHex(remote);
    if (this.deps.trust.isTrusted(remote)) {
      this.finishHandshake();
    } else {
      // Nothing is sent over the channel until a person approves this key.
      this.setState('awaiting-approval');
      this.deps.events.onApproval(this, this.remoteHex);
    }
  }

  /** The user approved the remote key shown in the approval prompt. */
  approve(): void {
    if (this.state !== 'awaiting-approval' || !this.remoteHex || !this.hs) return;
    const bytes = hexToBytes(this.remoteHex);
    this.deps.trust.pin(bytes);
    this.finishHandshake();
  }

  private openTransport(body: Uint8Array): void {
    const frame = this.deps.mesh.decodeFrame(this.session!.open(body));
    try {
      this.deps.events.onFrame(this, frame.channelId, frame.payload);
    } finally {
      frame.free();
    }
  }

  private finishHandshake(): void {
    this.session = this.hs!.finish(this.deps.trust);
    this.hs = undefined;
    this.heartbeat = setInterval(() => this.sendHeartbeat(), HEARTBEAT_MS);
    this.setState('ready');
    // Frames that arrived during the approval wait, in the order they were sent.
    const held = this.heldInbound.splice(0);
    this.heldBytes = 0;
    for (const body of held) this.openTransport(body);
    this.sendHeartbeat();
  }

  private sendHeartbeat(): void {
    this.send(SYSTEM_CHANNEL, this.deps.mesh.encodeHeartbeat(this.heartbeatSeq++ >>> 0));
  }

  // ----- app traffic -----

  /** Send one payload on a mesh channel, encrypted end to end over the link. */
  send(channelId: number, payload: Uint8Array): void {
    if (this.state !== 'ready' || !this.session || !this.dc) {
      throw new Error(`link ${this.id} is not ready`);
    }
    if (this.queuedBytes + payload.length > MAX_QUEUED_BYTES) {
      throw new Error(`send queue full on link ${this.id}`);
    }
    const seq = this.seq[channelId]++;
    const frame = this.deps.mesh.encodeFrame(channelId, seq, payload);
    this.outbox.enqueue(channelId, frame);
    this.queuedBytes += frame.length;
    this.pump();
  }

  /** Move queued frames onto the data channel while it has room. Scheduling is the core's weighted round robin. */
  private pump(): void {
    if (this.state !== 'ready' || !this.session || !this.dc) return;
    while (this.dc.bufferedAmount < HIGH_WATER) {
      const next = this.outbox.nextFrame();
      if (!next) break;
      this.queuedBytes -= next.frame.length;
      this.sendRaw(TAG_TRANSPORT, this.session.seal(next.frame));
    }
  }

  /** Bytes still waiting to leave this device on this link. */
  pendingBytes(): number {
    return this.queuedBytes;
  }

  close(): void {
    clearInterval(this.heartbeat);
    try {
      this.dc?.close();
    } finally {
      this.pc.close();
      this.setState('closed');
    }
  }

  private sendRaw(tag: number, body: Uint8Array): void {
    if (!this.dc || this.dc.readyState !== 'open') throw new Error('data channel not open');
    this.dc.send(concat(new Uint8Array([tag]), body) as Uint8Array<ArrayBuffer>);
  }

  private setState(s: LinkState): void {
    if (this.state === s) return;
    this.state = s;
    this.deps.events.onState(this);
  }

  private fail(err: unknown): void {
    console.error(`link ${this.id}:`, err);
    this.setState('failed');
    this.close();
  }
}

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}
