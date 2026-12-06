// SPDX-License-Identifier: MIT OR Apache-2.0
// Device storage. Decision D9 (docs/decisions.md): the Noise identity private
// key is kept in IndexedDB unencrypted. Vault data is encrypted separately.
// Decision D10: the family key and peer name are kept in localStorage.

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
};
