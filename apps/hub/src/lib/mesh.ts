// SPDX-License-Identifier: MIT OR Apache-2.0
// Orchestrates identity, trust, Hub Mode, P2P Magic Link invites and chat.
// The UI subscribes to one immutable snapshot.
import type { Identity, Trust } from '../wasm/tpt_family_mesh_wasm';
import { loadMesh, type MeshModule } from './wasm';
import { HubClient, type HubEvent } from './hubClient';
import { PeerLink, type LinkState } from './peerLink';
import { identityStore, settings, trustStore } from './store';
import { toHex } from './hex';

/** Mesh channel 1 (tpt-chat, spec 3.1). */
export const CHAT_CHANNEL = 1;

export interface LinkView {
  id: string;
  label: string;
  mode: 'hub' | 'p2p';
  state: LinkState;
}

export interface Approval {
  linkId: string;
  label: string;
  remoteHex: string;
}

export interface ChatLine {
  id: number;
  from: string;
  text: string;
  mine: boolean;
}

export interface Snapshot {
  ready: boolean;
  identityFingerprint: string;
  hub: 'off' | 'connecting' | 'online' | 'offline';
  hubPeers: string[];
  links: LinkView[];
  approvals: Approval[];
  chat: ChatLine[];
  /** P2P: the invite link to share, once created. */
  invite: string;
  /** P2P: the reply link to send back, once an invite was accepted. */
  reply: string;
  notice: string;
}

type Listener = (s: Snapshot) => void;

interface HubSignal {
  kind: 'offer' | 'answer' | 'ice';
  sdp?: string;
  candidate?: RTCIceCandidateInit;
}

export class Mesh {
  private wasm?: MeshModule;
  private identity?: Identity;
  private trust?: Trust;
  private trusted = new Set<string>();
  private links = new Map<string, PeerLink>();
  private labels = new Map<string, string>();
  private hub?: HubClient;
  private p2pCounter = 0;
  private pendingInviteId?: string;
  private chatCounter = 0;
  private listeners = new Set<Listener>();
  private encoder = new TextEncoder();
  private decoder = new TextDecoder();
  private snap: Snapshot = {
    ready: false,
    identityFingerprint: '',
    hub: 'off',
    hubPeers: [],
    links: [],
    approvals: [],
    chat: [],
    invite: '',
    reply: '',
    notice: '',
  };

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    fn(this.snap);
    return () => this.listeners.delete(fn);
  }

  /** Load wasm, the device identity and the approved keys. Safe to call twice. */
  async init(): Promise<void> {
    if (this.snap.ready) return;
    const wasm = await loadMesh();
    this.wasm = wasm;
    let stored = await identityStore.load();
    if (!stored) {
      const fresh = new wasm.Identity();
      stored = { public: fresh.publicKey, private: fresh.privateKey };
      await identityStore.save(stored);
    }
    this.identity = wasm.Identity.fromParts(stored.public, stored.private);
    const trust = new wasm.Trust();
    this.trust = trust;
    for (const hex of await trustStore.load()) {
      this.trusted.add(hex);
      trust.pin(hexToBytes(hex));
    }
    this.update({
      ready: true,
      identityFingerprint: toHex(stored.public).slice(0, 16),
    });
  }

  // ----- Hub Mode -----

  connectHub(peerId: string, familyKey: string): void {
    settings.peerId = peerId;
    settings.familyKey = familyKey;
    this.hub?.stop();
    this.hub = new HubClient({
      url: HubClient.defaultUrl(),
      peerId,
      familyKey,
      onEvent: (e) => this.onHubEvent(e),
    });
    this.update({ hub: 'connecting', notice: '' });
    this.hub.start();
  }

  disconnectHub(): void {
    this.hub?.stop();
    this.hub = undefined;
    this.update({ hub: 'off', hubPeers: [] });
  }

  /** Start a WebRTC connection to a peer who is online at the hub. */
  async callHubPeer(peerId: string): Promise<void> {
    const hub = this.requireHub();
    const id = `hub:${peerId}`;
    this.dropLink(id);
    const link = this.newLink(id, true, 'hub', peerId);
    const offer = await link.createOffer();
    hub.send(peerId, { kind: 'offer', sdp: offer } satisfies HubSignal);
  }

  private async onHubEvent(e: HubEvent): Promise<void> {
    switch (e.type) {
      case 'online':
        this.update({ hub: 'online', hubPeers: e.peers, notice: '' });
        break;
      case 'peers':
        this.update({ hubPeers: e.peers });
        break;
      case 'offline':
        this.update({ hub: 'offline', hubPeers: [] });
        break;
      case 'error':
        this.update({ notice: `hub: ${e.message}` });
        break;
      case 'signal':
        await this.onHubSignal(e.from, e.payload as HubSignal).catch((err) =>
          this.update({ notice: `signal from ${e.from} failed: ${String(err)}` }),
        );
        break;
    }
  }

  private async onHubSignal(from: string, msg: HubSignal): Promise<void> {
    const id = `hub:${from}`;
    switch (msg.kind) {
      case 'offer': {
        this.dropLink(id);
        const link = this.newLink(id, false, 'hub', from);
        const answer = await link.acceptOffer(msg.sdp!);
        this.hub?.send(from, { kind: 'answer', sdp: answer } satisfies HubSignal);
        break;
      }
      case 'answer':
        await this.links.get(id)?.acceptAnswer(msg.sdp!);
        break;
      case 'ice':
        if (msg.candidate) await this.links.get(id)?.addRemoteCandidate(msg.candidate);
        break;
    }
  }

  // ----- P2P Magic Link (spec 7.2) -----

  /** Create an invite: an SDP offer packed into a link, with all ICE candidates. */
  async createInvite(): Promise<void> {
    const wasm = this.requireWasm();
    const id = `p2p:${++this.p2pCounter}`;
    const link = this.newLink(id, true, 'p2p', undefined);
    await link.createOffer();
    await link.waitForIceGathering();
    const invite = wasm.magicLinkEncode(this.linkBase(), 'offer', link.localSdp());
    this.pendingInviteId = id;
    this.update({ invite, reply: '', notice: 'Invite ready. Send the link to the other device.' });
  }

  /** Accept someone's invite and produce the reply link to send back. */
  async acceptInvite(text: string): Promise<void> {
    const wasm = this.requireWasm();
    const decoded = wasm.magicLinkDecode(text.trim());
    if (decoded.kind !== 'offer') throw new Error('that link is a reply, not an invite');
    const id = `p2p:${++this.p2pCounter}`;
    const link = this.newLink(id, false, 'p2p', undefined);
    await link.acceptOffer(decoded.sdp);
    await link.waitForIceGathering();
    const reply = wasm.magicLinkEncode(this.linkBase(), 'answer', link.localSdp());
    this.update({ reply, notice: 'Reply ready. Send it back to finish the connection.' });
  }

  /** Finish the invite we created, using the reply from the other device. */
  async completeInvite(text: string): Promise<void> {
    const wasm = this.requireWasm();
    const decoded = wasm.magicLinkDecode(text.trim());
    if (decoded.kind !== 'answer') throw new Error('that link is an invite, not a reply');
    const id = this.pendingInviteId;
    const link = id ? this.links.get(id) : undefined;
    if (!link) throw new Error('create an invite first');
    await link.acceptAnswer(decoded.sdp);
    this.update({ notice: 'Connecting…' });
  }

  // ----- approvals and chat -----

  approve(linkId: string): void {
    const link = this.links.get(linkId);
    if (!link || !link.remoteHex) return;
    this.trusted.add(link.remoteHex);
    trustStore.save([...this.trusted]).catch((err) =>
      this.update({ notice: `could not save trust: ${String(err)}` }),
    );
    link.approve();
    this.update({ approvals: this.snap.approvals.filter((a) => a.linkId !== linkId) });
  }

  reject(linkId: string): void {
    this.dropLink(linkId);
    this.update({ approvals: this.snap.approvals.filter((a) => a.linkId !== linkId) });
  }

  sendChat(text: string): void {
    const body = text.trim();
    if (!body) return;
    const ready = [...this.links.values()].filter((l) => l.state === 'ready');
    if (ready.length === 0) {
      this.update({ notice: 'No connected peers yet.' });
      return;
    }
    const bytes = this.encoder.encode(body);
    for (const link of ready) link.send(CHAT_CHANNEL, bytes);
    this.addChat({ from: 'me', text: body, mine: true });
  }

  // ----- internals -----

  private newLink(id: string, initiator: boolean, mode: 'hub' | 'p2p', label?: string): PeerLink {
    const wasm = this.requireWasm();
    if (label) this.labels.set(id, label);
    const link = new PeerLink(id, initiator, {
      mesh: wasm,
      identity: this.requireIdentity(),
      trust: this.requireTrust(),
      events: {
        onState: (l) => this.onLinkState(l),
        onApproval: (l, hex) => this.onApproval(l, hex),
        onFrame: (l, channel, payload) => this.onFrame(l, channel, payload),
        onIceCandidate: (l, candidate) => {
          if (mode === 'hub' && this.hub?.connected) {
            this.hub.send(id.slice('hub:'.length), { kind: 'ice', candidate } satisfies HubSignal);
          }
        },
      },
    });
    this.links.set(id, link);
    this.emitLinks();
    return link;
  }

  private dropLink(id: string): void {
    const link = this.links.get(id);
    if (link) link.close();
    this.links.delete(id);
  }

  private onLinkState(link: PeerLink): void {
    if (link.state === 'closed' || link.state === 'failed') {
      this.links.delete(link.id);
      this.update({ approvals: this.snap.approvals.filter((a) => a.linkId !== link.id) });
    }
    this.emitLinks();
  }

  private onApproval(link: PeerLink, remoteHex: string): void {
    const approval: Approval = { linkId: link.id, label: this.labelFor(link.id, remoteHex), remoteHex };
    this.update({ approvals: [...this.snap.approvals, approval] });
  }

  private onFrame(link: PeerLink, channelId: number, payload: Uint8Array): void {
    if (channelId !== CHAT_CHANNEL) return;
    this.addChat({ from: this.labelFor(link.id, link.remoteHex), text: this.decoder.decode(payload), mine: false });
  }

  private labelFor(linkId: string, remoteHex?: string): string {
    return this.labels.get(linkId) ?? (remoteHex ? `device ${remoteHex.slice(0, 8)}` : linkId);
  }

  private addChat(line: Omit<ChatLine, 'id'>): void {
    this.update({ chat: [...this.snap.chat, { id: ++this.chatCounter, ...line }] });
  }

  private emitLinks(): void {
    const links: LinkView[] = [...this.links.values()].map((l) => ({
      id: l.id,
      label: this.labelFor(l.id, l.remoteHex),
      mode: l.id.startsWith('hub:') ? 'hub' : 'p2p',
      state: l.state,
    }));
    this.update({ links });
  }

  /** Show a short message to the user. */
  notify(message: string): void {
    this.update({ notice: message });
  }

  private update(patch: Partial<Snapshot>): void {
    this.snap = { ...this.snap, ...patch };
    for (const fn of this.listeners) fn(this.snap);
  }

  /** Magic Links point at the page the user is on, which is the tpt-cortex address. */
  private linkBase(): string {
    return `${location.origin}/`;
  }

  private requireWasm(): MeshModule {
    if (!this.wasm) throw new Error('mesh is not initialised');
    return this.wasm;
  }

  private requireIdentity(): Identity {
    if (!this.identity) throw new Error('mesh is not initialised');
    return this.identity;
  }

  private requireTrust(): Trust {
    if (!this.trust) throw new Error('mesh is not initialised');
    return this.trust;
  }

  private requireHub(): HubClient {
    if (!this.hub?.connected) throw new Error('not connected to the hub');
    return this.hub;
  }
}

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export const mesh = new Mesh();
