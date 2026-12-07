// SPDX-License-Identifier: MIT OR Apache-2.0
// Orchestrates identity, trust, Hub Mode, P2P Magic Link invites, presence and
// the apps (chat, lists, calendar, album, vault). The UI subscribes to one
// immutable snapshot.
import type { Identity, Trust } from '../wasm/tpt_family_mesh_wasm';
import { loadMesh, type MeshModule } from './wasm';
import { HubClient, type HubEvent } from './hubClient';
import { PeerLink, type LinkState } from './peerLink';
import { parseIceServers } from './iceConfig';
import { identityStore, labelKeyStore, settings, trustStore, type HubMode } from './store';
import { estimatePassphrase, type StrengthReport } from './passphrase';
import { SyncedDoc, withTag } from './syncDoc';
import { Album, type FullState, type PhotoMeta } from './album';
import { Vault, type EntryRow } from './vault';
import { toHex } from './hex';
import { checkLabelKey, deliveryState, freshEditors, isOnline, type DeliveryState } from './logic';
import {
  ALBUM_CHANNEL,
  CALENDAR_CHANNEL,
  CHAT_CHANNEL,
  DOC_BATCH_MS,
  LISTS_CHANNEL,
  LISTS_PRESENCE,
  PRESENCE_TIMEOUT_MS,
  SYNC_STATE_VECTOR,
  SYNC_UPDATE,
  SYS_HEARTBEAT,
  SYS_SYNC_REQUEST,
  SYSTEM_CHANNEL,
  VAULT_CHANNEL,
  BLOB_FIRST_CHANNEL,
  BLOB_LAST_CHANNEL,
} from './channels';

export interface LinkView {
  id: string;
  label: string;
  mode: 'hub' | 'p2p';
  state: LinkState;
  online: boolean;
}

export interface Approval {
  linkId: string;
  label: string;
  remoteHex: string;
  /** Set when this label was approved before under a different key. */
  changedFrom?: string;
}

export interface ChatLine {
  id: string;
  from: string;
  text: string;
  mine: boolean;
  at: number;
  state?: DeliveryState;
}

export interface ListView {
  id: string;
  name: string;
  items: { id: string; text: string; done: boolean }[];
}

export interface EventView {
  id: string;
  title: string;
  start: string;
  end: string;
  notes: string;
}

export interface TrustedView {
  hex: string;
  label?: string;
}

export interface EditorView {
  label: string;
  listId: string;
}

export interface PresenceView {
  id: string;
  label: string;
  online: boolean;
}

export interface VaultView {
  exists: boolean;
  unlocked: boolean;
  deriveMs?: number;
  rows: EntryRow[];
}

export interface Snapshot {
  ready: boolean;
  identityFingerprint: string;
  hub: 'off' | 'connecting' | 'online' | 'offline';
  hubPeers: string[];
  hubReachable?: boolean;
  mode: HubMode;
  effectiveMode: 'hub' | 'p2p';
  links: LinkView[];
  presence: PresenceView[];
  approvals: Approval[];
  trusted: TrustedView[];
  chat: ChatLine[];
  lists: ListView[];
  editors: EditorView[];
  events: EventView[];
  photos: PhotoMeta[];
  /** Full-size state per photo id: owned, ready (URL set), fetching, or none. */
  fullSize: Record<string, { state: FullState; url?: string }>;
  vault: VaultView;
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

interface ChatMsg {
  id: string;
  device: string;
  name: string;
  text: string;
  at: number;
}

interface EditingHint {
  device: string;
  name: string;
  listId: string;
  at: number;
}

const HUB_CHECK_MS = 30_000;
const HUB_CHECK_TIMEOUT_MS = 3_000;
const EDITOR_TTL_MS = 4_000;
const EDITING_REFRESH_MS = 2_000;

export class Mesh {
  private wasm?: MeshModule;
  private identity?: Identity;
  private trust?: Trust;
  private trusted = new Set<string>();
  private labelKeys: Record<string, string> = {};
  private links = new Map<string, PeerLink>();
  private labels = new Map<string, string>();
  private lastSeen = new Map<string, number>();
  private hub?: HubClient;
  private p2pCounter = 0;
  private pendingInviteId?: string;
  private listeners = new Set<Listener>();
  private encoder = new TextEncoder();
  private decoder = new TextDecoder();
  private docs = new Map<number, SyncedDoc>();
  private chat!: SyncedDoc;
  private lists!: SyncedDoc;
  private calendar!: SyncedDoc;
  private album!: Album;
  private vault!: Vault;
  private editors = new Map<string, EditingHint>();
  private editingListId?: string;
  private editingTimer?: ReturnType<typeof setInterval>;
  private chatVisible = false;
  private hubCheckTimer?: ReturnType<typeof setInterval>;
  private tickTimer?: ReturnType<typeof setInterval>;
  private deviceId = '';
  private snap: Snapshot = emptySnapshot();

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    fn(this.snap);
    return () => this.listeners.delete(fn);
  }

  /** Load wasm, the device identity, the approved keys and the app documents. Safe to call twice. */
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
    this.deviceId = toHex(stored.public);
    const trust = new wasm.Trust();
    this.trust = trust;
    for (const hex of await trustStore.load()) {
      this.trusted.add(hex);
      trust.pin(hexToBytes(hex));
    }
    this.labelKeys = await labelKeyStore.load();

    this.chat = this.makeDoc(CHAT_CHANNEL);
    this.lists = this.makeDoc(LISTS_CHANNEL);
    this.calendar = this.makeDoc(CALENDAR_CHANNEL);
    const vaultDoc = this.makeDoc(VAULT_CHANNEL);
    await Promise.all([this.chat, this.lists, this.calendar, vaultDoc].map((d) => d.restore()));

    this.vault = new Vault(wasm, vaultDoc, () => this.refreshView());
    this.album = new Album(
      wasm,
      this.makeDoc(ALBUM_CHANNEL),
      this.deviceId,
      () => this.readyLinks(),
      () => this.refreshView(),
      (message) => this.notify(message),
    );
    await this.docs.get(ALBUM_CHANNEL)!.restore();

    this.chat.onChange(() => this.onChatChanged());
    for (const d of this.docs.values()) d.onChange(() => this.refreshView());

    this.update({ ready: true, identityFingerprint: this.deviceId.slice(0, 16) });
    this.tickTimer = setInterval(() => this.tick(), 1_000);
    this.hubCheckTimer = setInterval(() => void this.checkHub(), HUB_CHECK_MS);
    await this.checkHub();
    this.maybeAutoConnect();
    this.refreshView();
  }

  private makeDoc(channel: number): SyncedDoc {
    const doc = new SyncedDoc(channel, DOC_BATCH_MS[channel] ?? 0, (payload) =>
      this.broadcast(channel, payload),
    );
    this.docs.set(channel, doc);
    return doc;
  }

  // ----- hub reachability and mode (spec 7.1: Hub when tpt-cortex answers, else P2P) -----

  /** Check whether tpt-cortex answers on this origin. */
  async checkHub(): Promise<void> {
    let reachable = false;
    try {
      const res = await fetch('/health', {
        cache: 'no-store',
        signal: AbortSignal.timeout(HUB_CHECK_TIMEOUT_MS),
      });
      reachable = res.ok;
    } catch {
      reachable = false;
    }
    const changed = reachable !== this.snap.hubReachable;
    this.update({ hubReachable: reachable });
    if (changed) this.refreshView();
    this.maybeAutoConnect();
  }

  private maybeAutoConnect(): void {
    if (this.snap.effectiveMode !== 'hub' && settings.mode !== 'hub') return;
    if (this.hub || !this.snap.hubReachable) return;
    const peerId = settings.peerId;
    const familyKey = settings.familyKey;
    if (!peerId || !familyKey) return;
    if (settings.mode === 'auto') this.connectHub(peerId, familyKey);
  }

  /**
   * Switch between Hub, P2P and automatic selection. Existing peer links stay
   * up, because they are direct WebRTC connections. Only the signaling socket
   * is closed when the mode leaves Hub.
   */
  setMode(mode: HubMode): void {
    settings.mode = mode;
    if (mode === 'p2p') this.disconnectHub();
    this.refreshView();
    if (mode !== 'p2p') this.maybeAutoConnect();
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

  // ----- approvals and trust -----

  approve(linkId: string): void {
    const link = this.links.get(linkId);
    if (!link || !link.remoteHex) return;
    this.trusted.add(link.remoteHex);
    const label = this.labels.get(linkId);
    if (label) this.labelKeys[label] = link.remoteHex;
    this.saveTrust();
    link.approve();
    this.update({ approvals: this.snap.approvals.filter((a) => a.linkId !== linkId) });
  }

  reject(linkId: string): void {
    this.dropLink(linkId);
    this.update({ approvals: this.snap.approvals.filter((a) => a.linkId !== linkId) });
  }

  /** Remove a key from the trust list, and drop any live link using it. */
  revoke(hex: string): void {
    this.trusted.delete(hex);
    this.trust?.revoke(hexToBytes(hex));
    for (const [label, key] of Object.entries(this.labelKeys)) {
      if (key === hex) delete this.labelKeys[label];
    }
    for (const link of [...this.links.values()]) {
      if (link.remoteHex === hex) this.dropLink(link.id);
    }
    this.saveTrust();
    this.refreshView();
  }

  private saveTrust(): void {
    trustStore
      .save([...this.trusted])
      .catch((err) => this.notify(`could not save trust: ${String(err)}`));
    labelKeyStore
      .save(this.labelKeys)
      .catch((err) => this.notify(`could not save names: ${String(err)}`));
  }

  // ----- chat -----

  setChatVisible(visible: boolean): void {
    this.chatVisible = visible;
    if (visible) this.markChatRead();
  }

  sendChat(text: string): void {
    const body = text.trim();
    if (!body) return;
    // The message is saved locally even when no peer is connected. It reaches
    // devices that connect later, through the state-vector catch-up.
    const connected = this.readyLinks().length > 0;
    const msg: ChatMsg = {
      id: `${this.deviceId.slice(0, 12)}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
      device: this.deviceId,
      name: this.myName(),
      text: body,
      at: Date.now(),
    };
    this.chat.transact((doc) => doc.getArray<ChatMsg>('messages').push([msg]));
    if (!connected) this.notify('Saved. Devices that connect later will receive it.');
  }

  private onChatChanged(): void {
    // Receipts are written outside the observer that triggered them.
    queueMicrotask(() => {
      const messages = this.chat.doc.getArray<ChatMsg>('messages').toArray();
      const receipts = this.chat.doc.getMap<string>('receipts');
      const want: [string, string][] = [];
      for (const m of messages) {
        if (m.device === this.deviceId) continue;
        const key = `${m.id}|${this.deviceId}`;
        if (!receipts.has(key)) want.push([key, 'delivered']);
        if (this.chatVisible && receipts.get(key) !== 'read') want.push([key, 'read']);
      }
      if (want.length > 0) {
        this.chat.transact((doc) => {
          const map = doc.getMap<string>('receipts');
          for (const [k, v] of want) map.set(k, v);
        });
      }
    });
    this.refreshView();
  }

  private markChatRead(): void {
    this.onChatChanged();
  }

  // ----- lists -----

  createList(name: string): void {
    const clean = name.trim().slice(0, 80);
    if (!clean) return;
    const id = randomId();
    this.lists.transact((doc) => doc.getMap<{ name: string }>('lists').set(id, { name: clean }));
  }

  removeList(id: string): void {
    this.lists.transact((doc) => {
      const items = doc.getMap<{ listId: string }>('items');
      for (const [itemId, item] of items.entries()) if (item.listId === id) items.delete(itemId);
      doc.getMap('lists').delete(id);
    });
  }

  addItem(listId: string, text: string): void {
    const clean = text.trim().slice(0, 300);
    if (!clean) return;
    this.lists.transact((doc) =>
      doc.getMap<{ listId: string; text: string; done: boolean }>('items').set(randomId(), {
        listId,
        text: clean,
        done: false,
      }),
    );
  }

  toggleItem(id: string): void {
    this.lists.transact((doc) => {
      const items = doc.getMap<{ listId: string; text: string; done: boolean }>('items');
      const item = items.get(id);
      if (item) items.set(id, { ...item, done: !item.done });
    });
  }

  removeItem(id: string): void {
    this.lists.transact((doc) => doc.getMap('items').delete(id));
  }

  /** Tell peers which list this device is editing. Ephemeral, never stored. */
  setEditing(listId: string | undefined): void {
    this.editingListId = listId;
    clearInterval(this.editingTimer);
    this.editingTimer = undefined;
    if (listId) {
      this.broadcastEditing();
      this.editingTimer = setInterval(() => this.broadcastEditing(), EDITING_REFRESH_MS);
    }
  }

  private broadcastEditing(): void {
    if (!this.editingListId) return;
    const body = this.encoder.encode(
      JSON.stringify({ device: this.deviceId, name: this.myName(), listId: this.editingListId }),
    );
    this.broadcast(LISTS_CHANNEL, withTag(LISTS_PRESENCE, body));
  }

  // ----- calendar -----

  saveEvent(ev: { id?: string; title: string; start: string; end: string; notes: string }): void {
    const title = ev.title.trim().slice(0, 200);
    if (!title) throw new Error('an event needs a title');
    if (!ev.start || !ev.end || ev.end < ev.start)
      throw new Error('the end must be after the start');
    const id = ev.id ?? randomId();
    this.calendar.transact((doc) =>
      doc.getMap<Omit<EventView, 'id'>>('events').set(id, {
        title,
        start: ev.start,
        end: ev.end,
        notes: ev.notes.slice(0, 1000),
      }),
    );
  }

  removeEvent(id: string): void {
    this.calendar.transact((doc) => doc.getMap('events').delete(id));
  }

  // ----- album -----

  async importPhoto(file: File): Promise<void> {
    await this.album.importFile(file);
  }

  fetchPhoto(id: string): void {
    this.album.fetch(id);
  }

  photoUrl(id: string): string | undefined {
    return this.album.fullUrl(id);
  }

  photoState(id: string) {
    return this.album.stateOf(id);
  }

  // ----- vault -----

  /** Strength from the core checker: 'weak', 'fair' or 'strong', with warnings. */
  passphraseStrength(passphrase: string): Promise<StrengthReport> {
    return estimatePassphrase(this.requireWasm(), passphrase);
  }

  /** Creates the vault. Refuses a passphrase the estimator does not rate strong enough. */
  async vaultSetup(passphrase: string): Promise<void> {
    const report = await this.passphraseStrength(passphrase);
    if (!report.ok) throw new Error('Choose a stronger passphrase. Use several unrelated words.');
    this.vault.setup(passphrase);
  }

  vaultUnlock(passphrase: string): boolean {
    return this.vault.unlock(passphrase);
  }

  vaultLock(): void {
    this.vault.lock();
  }

  vaultTouch(): void {
    this.vault.touch();
  }

  vaultAdd(title: string, body: string): void {
    this.vault.add({ title: title.slice(0, 200), body: body.slice(0, 20_000) });
  }

  vaultRemove(id: string): void {
    this.vault.remove(id);
  }

  vaultContent(id: string) {
    return this.vault.content(id);
  }

  // ----- presence -----

  private tick(): void {
    const now = Date.now();
    const editors = freshEditors(this.editors, now, EDITOR_TTL_MS);
    const presence = this.presenceList(now);
    const unchanged =
      editors.length === this.snap.editors.length && presence.length === this.snap.presence.length;
    this.update({
      editors: editors.map((e) => ({ label: e.name, listId: e.listId })),
      presence,
    });
    if (!unchanged) this.refreshView();
  }

  private presenceList(now: number): PresenceView[] {
    return this.readyLinks().map((l) => ({
      id: l.id,
      label: this.labelFor(l.id, l.remoteHex),
      online: isOnline(this.lastSeen.get(l.id), now, PRESENCE_TIMEOUT_MS),
    }));
  }

  // ----- snapshot -----

  private refreshView(): void {
    const chatDoc = this.chat.doc;
    const messages = chatDoc.getArray<ChatMsg>('messages').toArray();
    const receipts = chatDoc.getMap<string>('receipts');
    const chat: ChatLine[] = messages.map((m) => {
      const line: ChatLine = {
        id: m.id,
        from: m.device === this.deviceId ? 'me' : m.name,
        text: m.text,
        mine: m.device === this.deviceId,
        at: m.at,
      };
      if (line.mine) {
        const seen: Record<string, 'delivered' | 'read'> = {};
        for (const [k, v] of receipts.entries()) {
          if (k.startsWith(`${m.id}|`)) seen[k.slice(m.id.length + 1)] = v as 'delivered' | 'read';
        }
        line.state = deliveryState(seen);
      }
      return line;
    });

    const lists: ListView[] = [];
    const listDoc = this.lists.doc;
    const items = listDoc.getMap<{ listId: string; text: string; done: boolean }>('items');
    for (const [id, l] of listDoc.getMap<{ name: string }>('lists').entries()) {
      const its: ListView['items'] = [];
      for (const [iid, it] of items.entries()) {
        if (it.listId === id) its.push({ id: iid, text: it.text, done: it.done });
      }
      lists.push({ id, name: l.name, items: its });
    }
    lists.sort((a, b) => a.name.localeCompare(b.name));

    const events: EventView[] = [];
    for (const [id, e] of this.calendar.doc.getMap<Omit<EventView, 'id'>>('events').entries()) {
      events.push({ id, ...e });
    }
    events.sort((a, b) => a.start.localeCompare(b.start));

    const vaultView: VaultView = {
      exists: this.vault.hasVault,
      unlocked: this.vault.unlocked,
      deriveMs: this.vault.deriveMs,
      rows: this.vault.rows(),
    };

    this.update({
      links: this.linkViews(),
      trusted: this.trustedViews(),
      chat,
      lists,
      events,
      photos: this.album.photos,
      fullSize: Object.fromEntries(
        this.album.photos.map((p) => [
          p.id,
          { state: this.album.stateOf(p.id), url: this.album.fullUrl(p.id) },
        ]),
      ),
      vault: vaultView,
      effectiveMode: this.effectiveMode(),
      mode: settings.mode,
    });
  }

  private effectiveMode(): 'hub' | 'p2p' {
    const mode = settings.mode;
    if (mode === 'hub') return 'hub';
    if (mode === 'p2p') return 'p2p';
    return this.snap.hubReachable ? 'hub' : 'p2p';
  }

  private linkViews(): LinkView[] {
    const now = Date.now();
    return [...this.links.values()].map((l) => ({
      id: l.id,
      label: this.labelFor(l.id, l.remoteHex),
      mode: l.id.startsWith('hub:') ? 'hub' : 'p2p',
      state: l.state,
      online: isOnline(this.lastSeen.get(l.id), now, PRESENCE_TIMEOUT_MS),
    }));
  }

  private trustedViews(): TrustedView[] {
    const names = new Map<string, string>();
    for (const [label, hex] of Object.entries(this.labelKeys)) names.set(hex, label);
    return [...this.trusted].map((hex) => ({ hex, label: names.get(hex) }));
  }

  // ----- links -----

  private newLink(id: string, initiator: boolean, mode: 'hub' | 'p2p', label?: string): PeerLink {
    const wasm = this.requireWasm();
    if (label) this.labels.set(id, label);
    const link = new PeerLink(id, initiator, {
      rtcConfig: { iceServers: parseIceServers(settings.iceServersText).servers },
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
    this.refreshView();
    return link;
  }

  private dropLink(id: string): void {
    const link = this.links.get(id);
    if (link) link.close();
    this.links.delete(id);
    this.lastSeen.delete(id);
  }

  private readyLinks(): PeerLink[] {
    return [...this.links.values()].filter((l) => l.state === 'ready');
  }

  private broadcast(channel: number, payload: Uint8Array): void {
    for (const link of this.readyLinks()) {
      try {
        link.send(channel, payload);
      } catch (err) {
        console.warn(`could not send on channel ${channel} to ${link.id}:`, err);
      }
    }
  }

  private onLinkState(link: PeerLink): void {
    if (link.state === 'ready') {
      this.lastSeen.set(link.id, Date.now());
      this.requestSync(link);
    }
    if (link.state === 'closed' || link.state === 'failed') {
      this.links.delete(link.id);
      this.lastSeen.delete(link.id);
      this.update({ approvals: this.snap.approvals.filter((a) => a.linkId !== link.id) });
    }
    this.refreshView();
  }

  /** On a new link, ask the peer for everything we are missing on each app channel. */
  private requestSync(link: PeerLink): void {
    for (const [channel, doc] of this.docs) {
      const sv = withTag(SYNC_STATE_VECTOR, doc.stateVector());
      const payload = new Uint8Array(2 + sv.length);
      payload[0] = SYS_SYNC_REQUEST;
      payload[1] = channel;
      payload.set(sv, 2);
      try {
        link.send(SYSTEM_CHANNEL, payload);
      } catch (err) {
        console.warn(`sync request failed on ${link.id}:`, err);
      }
    }
  }

  private onApproval(link: PeerLink, remoteHex: string): void {
    const rawLabel = this.labels.get(link.id);
    const check = checkLabelKey(this.labelKeys, rawLabel, remoteHex);
    const approval: Approval = {
      linkId: link.id,
      label: this.labelFor(link.id, remoteHex),
      remoteHex,
      changedFrom: check.kind === 'changed' ? check.previous : undefined,
    };
    this.update({ approvals: [...this.snap.approvals, approval] });
  }

  private onFrame(link: PeerLink, channelId: number, payload: Uint8Array): void {
    this.lastSeen.set(link.id, Date.now());
    try {
      if (channelId === SYSTEM_CHANNEL) {
        this.onSystem(link, payload);
        return;
      }
      if (channelId >= BLOB_FIRST_CHANNEL && channelId <= BLOB_LAST_CHANNEL) {
        this.album.onFrame(link, channelId, payload);
        return;
      }
      if (channelId === ALBUM_CHANNEL && this.album.onFrame(link, channelId, payload)) return;
      if (channelId === LISTS_CHANNEL && payload[0] === LISTS_PRESENCE) {
        this.onEditing(payload.subarray(1));
        return;
      }
      const doc = this.docs.get(channelId);
      if (!doc) return;
      doc.receive(payload);
    } catch (err) {
      console.error(`frame on channel ${channelId} from ${link.id}:`, err);
      this.notify(`a message from ${this.labelFor(link.id, link.remoteHex)} could not be read`);
    }
  }

  private onSystem(link: PeerLink, payload: Uint8Array): void {
    if (payload[0] === SYS_HEARTBEAT) return;
    if (payload[0] !== SYS_SYNC_REQUEST) return; // unknown system tags are ignored
    const appChannel = payload[1];
    const body = payload.subarray(2);
    const doc = this.docs.get(appChannel);
    if (!doc || body[0] !== SYNC_STATE_VECTOR) return;
    link.send(appChannel, withTag(SYNC_UPDATE, doc.diffFor(body.subarray(1))));
  }

  private onEditing(body: Uint8Array): void {
    const hint = JSON.parse(this.decoder.decode(body)) as {
      device: string;
      name: string;
      listId: string;
    };
    if (typeof hint.listId !== 'string' || typeof hint.device !== 'string') return;
    this.editors.set(hint.device, { ...hint, at: Date.now() });
    this.refreshView();
  }

  private labelFor(linkId: string, remoteHex?: string): string {
    return this.labels.get(linkId) ?? (remoteHex ? `device ${remoteHex.slice(0, 8)}` : linkId);
  }

  private myName(): string {
    return settings.peerId || `device ${this.deviceId.slice(0, 8)}`;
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

function emptySnapshot(): Snapshot {
  return {
    ready: false,
    identityFingerprint: '',
    hub: 'off',
    hubPeers: [],
    mode: 'auto',
    effectiveMode: 'p2p',
    links: [],
    presence: [],
    approvals: [],
    trusted: [],
    chat: [],
    lists: [],
    editors: [],
    events: [],
    photos: [],
    fullSize: {},
    vault: { exists: false, unlocked: false, rows: [] },
    invite: '',
    reply: '',
    notice: '',
  };
}

function randomId(): string {
  return toHex(crypto.getRandomValues(new Uint8Array(8)));
}

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export const mesh = new Mesh();
