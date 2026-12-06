// SPDX-License-Identifier: MIT OR Apache-2.0
// Family album (spec 3.4). Photo metadata and thumbnails sync in the album Yjs
// document (channel 5). Full-size photos move as blob chunks on channels 6-15,
// pulled by the viewer and retransmitted for any chunks that were lost.
//
// Decision D13: photos are re-encoded through a canvas before sharing. That
// drops EXIF, including GPS location, and fixes the orientation.
import type { BlobReceiver, BlobSender } from '../wasm/tpt_family_mesh_wasm';
import type { MeshModule } from './wasm';
import type { SyncedDoc } from './syncDoc';
import { withTag } from './syncDoc';
import {
  ALBUM_CHANNEL,
  ALBUM_FETCH,
  ALBUM_RETRANSMIT,
  BLOB_FIRST_CHANNEL,
  BLOB_LAST_CHANNEL,
} from './channels';
import { fromHex, toHex } from './hex';
import { checkPhotoSize } from './logic';

export interface PhotoMeta {
  id: string;
  name: string;
  width: number;
  height: number;
  size: number;
  sha256: string;
  thumb: string;
  device: string;
  created: number;
}

/** What the album needs from a peer link. */
export interface Peer {
  id: string;
  pendingBytes(): number;
  send(channelId: number, payload: Uint8Array): void;
}

export type FullState = 'owned' | 'ready' | 'fetching' | 'none';

interface Inbound {
  receiver: BlobReceiver;
  expectedSha: Uint8Array;
  lastProgress: number;
  started: number;
}

const FETCH_TIMEOUT_MS = 60_000;
const RETRANSMIT_AFTER_MS = 2_000;
const PACE_LIMIT_BYTES = 4 * 1024 * 1024;
const THUMB_EDGE = 256;
const FULL_QUALITY = 0.92;

export class Album {
  private owned = new Map<string, Uint8Array>();
  private inbound = new Map<string, Inbound>();
  private urls = new Map<string, string>();
  private timer?: ReturnType<typeof setInterval>;

  constructor(
    private wasm: MeshModule,
    private doc: SyncedDoc,
    private deviceId: string,
    private peers: () => Peer[],
    private onChange: () => void,
    private onError: (message: string) => void,
  ) {}

  get photos(): PhotoMeta[] {
    const out: PhotoMeta[] = [];
    for (const meta of this.doc.doc.getMap<PhotoMeta>('photos').values()) out.push(meta);
    return out.sort((a, b) => b.created - a.created);
  }

  stateOf(id: string): FullState {
    if (this.owned.has(id)) return 'owned';
    if (this.urls.has(id)) return 'ready';
    if (this.inbound.has(id)) return 'fetching';
    return 'none';
  }

  fullUrl(id: string): string | undefined {
    return this.urls.get(id);
  }

  /** Import a picked file. Returns the new photo id. */
  async importFile(file: File): Promise<string> {
    const reason = checkPhotoSize(file.size);
    if (reason) throw new Error(reason);
    const bitmap = await createImageBitmap(file);
    try {
      const full = await encodeJpeg(bitmap, bitmap.width, bitmap.height, FULL_QUALITY);
      const scale = Math.min(1, THUMB_EDGE / Math.max(bitmap.width, bitmap.height));
      const thumbW = Math.max(1, Math.round(bitmap.width * scale));
      const thumbH = Math.max(1, Math.round(bitmap.height * scale));
      const thumbBlob = await encodeJpeg(bitmap, thumbW, thumbH, 0.8);
      const bytes = new Uint8Array(await full.arrayBuffer());
      const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
      const id = toHex(crypto.getRandomValues(new Uint8Array(16)));
      this.owned.set(id, bytes);
      const meta: PhotoMeta = {
        id,
        name: file.name.slice(0, 120),
        width: bitmap.width,
        height: bitmap.height,
        size: bytes.length,
        sha256: toHex(digest),
        thumb: await blobToDataUrl(thumbBlob),
        device: this.deviceId,
        created: Date.now(),
      };
      this.doc.transact(() => this.doc.doc.getMap<PhotoMeta>('photos').set(id, meta));
      this.onChange();
      return id;
    } finally {
      bitmap.close();
    }
  }

  /** Ask the peers for the full-size photo. */
  fetch(id: string): void {
    if (this.owned.has(id) || this.urls.has(id) || this.inbound.has(id)) return;
    const meta = this.doc.doc.getMap<PhotoMeta>('photos').get(id);
    if (!meta) throw new Error('unknown photo');
    const peers = this.peers();
    if (peers.length === 0) throw new Error('no connected peers have this photo yet');
    const blobId = fromHex(id);
    this.inbound.set(id, {
      receiver: new this.wasm.BlobReceiver(FETCH_TIMEOUT_MS),
      expectedSha: fromHex(meta.sha256),
      lastProgress: Date.now(),
      started: Date.now(),
    });
    for (const peer of peers) peer.send(ALBUM_CHANNEL, withTag(ALBUM_FETCH, blobId));
    this.startTimer();
    this.onChange();
  }

  /** Handle album-channel requests and blob chunks. Returns false if not ours. */
  onFrame(peer: Peer, channelId: number, payload: Uint8Array): boolean {
    if (channelId === ALBUM_CHANNEL && payload[0] === ALBUM_FETCH) {
      this.serve(peer, toHex(payload.subarray(1, 17)));
      return true;
    }
    if (channelId === ALBUM_CHANNEL && payload[0] === ALBUM_RETRANSMIT) {
      const req = this.wasm.decodeRetransmit(payload.subarray(1));
      this.serve(peer, toHex(req.blobId), Array.from(req.missing));
      return true;
    }
    if (channelId >= BLOB_FIRST_CHANNEL && channelId <= BLOB_LAST_CHANNEL) {
      this.acceptChunk(payload);
      return true;
    }
    return false;
  }

  dispose(): void {
    clearInterval(this.timer);
    for (const url of this.urls.values()) URL.revokeObjectURL(url);
    this.urls.clear();
  }

  // ----- sending -----

  private serve(peer: Peer, id: string, only?: number[]): void {
    const data = this.owned.get(id);
    if (!data) return;
    const sender: BlobSender = new this.wasm.BlobSender(fromHex(id), data);
    const count = sender.chunkCount();
    const indices = only ?? Array.from({ length: count }, (_, i) => i);
    void (async () => {
      try {
        for (const i of indices) {
          if (i >= count) continue;
          while (peer.pendingBytes() > PACE_LIMIT_BYTES) await sleep(20);
          // Spread chunks over the blob channels, so they multiplex with other traffic.
          const channel = BLOB_FIRST_CHANNEL + (i % (BLOB_LAST_CHANNEL - BLOB_FIRST_CHANNEL + 1));
          peer.send(channel, sender.chunk(i));
        }
      } catch (err) {
        console.error('album serve stopped:', err);
      } finally {
        sender.free();
      }
    })();
  }

  // ----- receiving -----

  private acceptChunk(payload: Uint8Array): void {
    const blobId = toHex(payload.subarray(0, 16));
    const entry = this.inbound.get(blobId);
    if (!entry) return;
    const now = Date.now();
    entry.receiver.acceptPayload(payload, now);
    entry.lastProgress = now;
    if (!entry.receiver.isComplete(fromHex(blobId))) {
      this.onChange();
      return;
    }
    try {
      const bytes = entry.receiver.finish(fromHex(blobId), entry.expectedSha);
      const url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: 'image/jpeg' }));
      this.urls.set(blobId, url);
    } catch (err) {
      this.onError(`photo ${blobId.slice(0, 8)} failed its checksum: ${String(err)}`);
    } finally {
      this.inbound.delete(blobId);
      this.onChange();
    }
  }

  private startTimer(): void {
    if (this.timer !== undefined) return;
    this.timer = setInterval(() => this.tick(), 1_000);
  }

  /** Re-request missing chunks, and give up on fetches that stopped making progress. */
  private tick(): void {
    const now = Date.now();
    for (const [id, entry] of this.inbound) {
      if (now - entry.started > FETCH_TIMEOUT_MS) {
        this.inbound.delete(id);
        this.onError(`photo ${id.slice(0, 8)} timed out`);
        this.onChange();
        continue;
      }
      if (now - entry.lastProgress < RETRANSMIT_AFTER_MS) continue;
      const missing = entry.receiver.missingFor(fromHex(id));
      if (missing.length === 0) continue;
      const req = this.wasm.encodeRetransmit(fromHex(id), missing);
      for (const peer of this.peers()) peer.send(ALBUM_CHANNEL, withTag(ALBUM_RETRANSMIT, req));
      entry.lastProgress = now;
    }
    if (this.inbound.size === 0) {
      clearInterval(this.timer);
      this.timer = undefined;
    }
  }
}

async function encodeJpeg(src: ImageBitmap, w: number, h: number, quality: number): Promise<Blob> {
  // Drawing to a fresh canvas and encoding it writes no EXIF or other metadata.
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas is not available');
  ctx.drawImage(src, 0, 0, w, h);
  return new Promise((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error('could not encode the image'))),
      'image/jpeg',
      quality,
    ),
  );
}

function blobToDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
