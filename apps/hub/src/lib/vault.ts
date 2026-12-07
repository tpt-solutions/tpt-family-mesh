// SPDX-License-Identifier: MIT OR Apache-2.0
// The family vault (spec 7.4, tpt-vault). Entries are sealed with a key derived
// from the vault passphrase (Argon2id, per-vault salt). The Yjs document that
// carries them holds ciphertext only, so peers and IndexedDB never see plaintext.
// The key lives in memory while unlocked, and locks after an idle period.
import type { VaultKey } from '../wasm/tpt_family_mesh_wasm';
import type { MeshModule } from './wasm';
import type { SyncedDoc } from './syncDoc';
import { fromHex, toHex } from './hex';

export const AUTO_LOCK_MS = 5 * 60_000;
const CHECK_PLAINTEXT = 'tpt-vault-check-v1';
/** Associated data for the check record. Entries use their own id (decision D15). */
const CHECK_AAD = 'tpt-vault-check';

export interface EntryContent {
  title: string;
  body: string;
}

export interface EntryRow {
  id: string;
  created: number;
  /** Present only while unlocked. */
  title?: string;
}

export class VaultLockedError extends Error {
  constructor() {
    super('the vault is locked');
  }
}

export class Vault {
  private key?: VaultKey;
  private lockTimer?: ReturnType<typeof setTimeout>;
  /** How long the last key derivation took on this device, in milliseconds. */
  deriveMs?: number;
  private encoder = new TextEncoder();
  private decoder = new TextDecoder();

  constructor(
    private wasm: MeshModule,
    private doc: SyncedDoc,
    private onChange: () => void,
    private autoLockMs = AUTO_LOCK_MS,
  ) {}

  private get meta() {
    return this.doc.doc.getMap<string>('meta');
  }

  private get entries() {
    return this.doc.doc.getMap<{ ct: string; created: number }>('entries');
  }

  get hasVault(): boolean {
    return this.meta.has('salt');
  }

  get unlocked(): boolean {
    return this.key !== undefined;
  }

  /** Create the vault. Fails if one already exists. */
  setup(passphrase: string): void {
    if (this.hasVault) throw new Error('the vault already exists');
    const salt = this.wasm.vaultNewSalt();
    const key = this.derive(passphrase, salt);
    const check = key.sealAad(this.encoder.encode(CHECK_PLAINTEXT), this.encoder.encode(CHECK_AAD));
    this.doc.transact(() => {
      this.meta.set('salt', toHex(salt));
      this.meta.set('check', bytesToB64(check));
    });
    this.install(key);
  }

  /** Returns false when the passphrase is wrong. */
  unlock(passphrase: string): boolean {
    if (!this.hasVault) throw new Error('create the vault first');
    const salt = fromHex(this.meta.get('salt')!);
    const key = this.derive(passphrase, salt);
    try {
      const plain = key.openAad(
        b64ToBytes(this.meta.get('check')!),
        this.encoder.encode(CHECK_AAD),
      );
      if (this.decoder.decode(plain) !== CHECK_PLAINTEXT) throw new Error('bad check');
    } catch {
      key.free();
      return false;
    }
    this.install(key);
    return true;
  }

  lock(): void {
    clearTimeout(this.lockTimer);
    this.key?.free();
    this.key = undefined;
    this.onChange();
  }

  /** Call on user activity, so the vault stays open while it is being used. */
  touch(): void {
    if (!this.key) return;
    clearTimeout(this.lockTimer);
    this.lockTimer = setTimeout(() => this.lock(), this.autoLockMs);
  }

  add(content: EntryContent): string {
    const key = this.requireKey();
    const id = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
    // The entry id is bound as associated data, so a ciphertext cannot be moved to another id.
    const sealed = key.sealAad(
      this.encoder.encode(JSON.stringify(content)),
      this.encoder.encode(id),
    );
    this.doc.transact(() => {
      this.entries.set(id, { ct: bytesToB64(sealed), created: Date.now() });
    });
    this.touch();
    return id;
  }

  remove(id: string): void {
    this.requireKey();
    this.doc.transact(() => this.entries.delete(id));
    this.touch();
  }

  /** Rows for the list. Titles appear only while unlocked. */
  rows(): EntryRow[] {
    const out: EntryRow[] = [];
    for (const [id, entry] of this.entries.entries()) {
      const row: EntryRow = { id, created: entry.created };
      if (this.key) row.title = this.content(id)?.title;
      out.push(row);
    }
    return out.sort((a, b) => b.created - a.created);
  }

  content(id: string): EntryContent | undefined {
    if (!this.key) return undefined;
    const entry = this.entries.get(id);
    if (!entry) return undefined;
    try {
      const plain = this.key.openAad(b64ToBytes(entry.ct), this.encoder.encode(id));
      return JSON.parse(this.decoder.decode(plain)) as EntryContent;
    } catch {
      return undefined;
    }
  }

  private derive(passphrase: string, salt: Uint8Array): VaultKey {
    const started = performance.now();
    const key = this.wasm.VaultKey.derive(passphrase, salt);
    this.deriveMs = Math.round(performance.now() - started);
    return key;
  }

  private install(key: VaultKey): void {
    this.key?.free();
    this.key = key;
    this.touch();
    this.onChange();
  }

  private requireKey(): VaultKey {
    if (!this.key) throw new VaultLockedError();
    return this.key;
  }
}

function bytesToB64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

function b64ToBytes(b64: string): Uint8Array {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}
