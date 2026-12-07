// SPDX-License-Identifier: MIT OR Apache-2.0
// Device storage. Decision D9 (docs/decisions.md): the Noise identity private
// key is kept in IndexedDB unencrypted. Vault data is encrypted separately.
// Decision D10: the family key and peer name are kept in localStorage.
// Yjs documents are stored as update bytes. The vault document holds ciphertext
// only, so its IndexedDB record contains no plaintext (spec 7.4).

const DB_NAME = 'tpt-family-hub';
const STORE = 'kv';

export interface StoredIdentity {
  public: Uint8Array;
  private: Uint8Array;
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(STORE);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function get<T>(key: string): Promise<T | undefined> {
  const db = await open();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, 'readonly');
    const req = tx.objectStore(STORE).get(key);
    req.onerror = () => reject(req.error);
    tx.oncomplete = () => {
      db.close();
      resolve(req.result as T | undefined);
    };
  });
}

async function put(key: string, value: unknown): Promise<void> {
  const db = await open();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, 'readwrite');
    tx.objectStore(STORE).put(value, key);
    tx.oncomplete = () => {
      db.close();
      resolve();
    };
    tx.onerror = () => reject(tx.error);
  });
}

export const identityStore = {
  load: () => get<StoredIdentity>('identity'),
  save: (id: StoredIdentity) => put('identity', id),
};

export const trustStore = {
  /** Hex public keys this device has approved. */
  load: async (): Promise<string[]> => (await get<string[]>('trusted')) ?? [],
  save: (keys: string[]) => put('trusted', keys),
};

/** Peer label (hub peer id) to the key last approved under that label. */
export const labelKeyStore = {
  load: async (): Promise<Record<string, string>> =>
    (await get<Record<string, string>>('labelKeys')) ?? {},
  save: (map: Record<string, string>) => put('labelKeys', map),
};

export const docStore = {
  load: (channel: number) => get<Uint8Array>(`doc:${channel}`),
  save: (channel: number, update: Uint8Array) => put(`doc:${channel}`, update),
};

export type HubMode = 'auto' | 'hub' | 'p2p';

export const settings = {
  get peerId(): string {
    return localStorage.getItem('tpt.peerId') ?? '';
  },
  set peerId(v: string) {
    localStorage.setItem('tpt.peerId', v);
  },
  get familyKey(): string {
    return localStorage.getItem('tpt.familyKey') ?? '';
  },
  set familyKey(v: string) {
    localStorage.setItem('tpt.familyKey', v);
  },
  /** Optional ICE servers as JSON text. Parsed by iceConfig.ts. */
  get iceServersText(): string {
    return localStorage.getItem('tpt.iceServers') ?? '';
  },
  set iceServersText(v: string) {
    if (v.trim() === '') localStorage.removeItem('tpt.iceServers');
    else localStorage.setItem('tpt.iceServers', v);
  },
  get mode(): HubMode {
    const v = localStorage.getItem('tpt.mode');
    return v === 'hub' || v === 'p2p' ? v : 'auto';
  },
  set mode(v: HubMode) {
    localStorage.setItem('tpt.mode', v);
  },
};
