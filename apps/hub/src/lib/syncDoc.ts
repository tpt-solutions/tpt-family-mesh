// SPDX-License-Identifier: MIT OR Apache-2.0
// One Yjs document bound to one mesh channel. Local edits are batched for the
// channel's window (spec 8: lists 50 ms, calendar 500 ms, chat immediate) and
// sent as SyncMsg update frames. Remote updates are applied with a REMOTE
// origin, so they are not echoed back. The document is saved to IndexedDB.
import * as Y from 'yjs';
import { SYNC_UPDATE, SYNC_STATE_VECTOR } from './channels';
import { docStore } from './store';

const REMOTE = Symbol('remote');
const SAVE_DEBOUNCE_MS = 500;

export class SyncedDoc {
  readonly doc = new Y.Doc();
  private pending: Uint8Array[] = [];
  private flushTimer?: ReturnType<typeof setTimeout>;
  private saveTimer?: ReturnType<typeof setTimeout>;
  private listeners = new Set<() => void>();

  constructor(
    readonly channel: number,
    private batchMs: number,
    /** Called with a complete SyncMsg payload, ready for a frame on `channel`. */
    private send: (payload: Uint8Array) => void,
  ) {
    this.doc.on('update', (update: Uint8Array, origin: unknown) => {
      if (origin === REMOTE) return;
      this.pending.push(update);
      this.scheduleFlush();
      this.scheduleSave();
    });
    this.doc.on('update', () => this.notify());
  }

  /** Load a saved document, if any. Call before connecting to peers. */
  async restore(): Promise<void> {
    const saved = await docStore.load(this.channel).catch(() => undefined);
    if (saved) Y.applyUpdate(this.doc, saved, REMOTE);
  }

  /** Subscribe to content changes, local or remote. */
  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private notify(): void {
    for (const fn of this.listeners) fn();
  }

  stateVector(): Uint8Array {
    return Y.encodeStateVector(this.doc);
  }

  /** The update a peer with state vector `remoteSv` is missing. */
  diffFor(remoteSv: Uint8Array): Uint8Array {
    return Y.encodeStateAsUpdate(this.doc, remoteSv);
  }

  /** Apply a SyncMsg payload received from a peer. */
  receive(payload: Uint8Array): void {
    const tag = payload[0];
    const body = payload.subarray(1);
    if (tag === SYNC_UPDATE) {
      Y.applyUpdate(this.doc, body, REMOTE);
    } else if (tag !== SYNC_STATE_VECTOR) {
      throw new Error(`unknown sync tag ${tag} on channel ${this.channel}`);
    }
  }

  /** Send everything the document has now, once, to a newly connected peer. */
  flushNow(): void {
    this.flush();
  }

  private scheduleFlush(): void {
    if (this.flushTimer !== undefined) return;
    this.flushTimer = setTimeout(() => this.flush(), this.batchMs);
  }

  private flush(): void {
    clearTimeout(this.flushTimer);
    this.flushTimer = undefined;
    if (this.pending.length === 0) return;
    const merged = Y.mergeUpdates(this.pending.splice(0));
    this.send(withTag(SYNC_UPDATE, merged));
  }

  private scheduleSave(): void {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => {
      docStore.save(this.channel, Y.encodeStateAsUpdate(this.doc)).catch((err) => {
        console.error(`could not save channel ${this.channel}:`, err);
      });
    }, SAVE_DEBOUNCE_MS);
  }

  /** Run a local change inside a transaction, so it is one update. */
  transact(fn: (doc: Y.Doc) => void): void {
    this.doc.transact(() => fn(this.doc));
  }

  destroy(): void {
    clearTimeout(this.flushTimer);
    clearTimeout(this.saveTimer);
    this.doc.destroy();
  }
}

export function withTag(tag: number, body: Uint8Array): Uint8Array {
  const out = new Uint8Array(body.length + 1);
  out[0] = tag;
  out.set(body, 1);
  return out;
}

export { REMOTE };
