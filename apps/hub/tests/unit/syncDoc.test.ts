// SPDX-License-Identifier: MIT OR Apache-2.0
// Two Yjs documents exchanging SyncMsg payloads, the way two devices do.
import { describe, expect, it, vi } from 'vitest';
import { SYNC_STATE_VECTOR, SYNC_UPDATE } from '../../src/lib/channels';
import { SyncedDoc, withTag } from '../../src/lib/syncDoc';

vi.mock('../../src/lib/store', () => ({
  docStore: { load: async () => undefined, save: async () => undefined },
}));

function pair(batchMs = 0) {
  const outA: Uint8Array[] = [];
  const outB: Uint8Array[] = [];
  const a = new SyncedDoc(1, batchMs, (p) => outA.push(p));
  const b = new SyncedDoc(1, batchMs, (p) => outB.push(p));
  return { a, b, outA, outB };
}

const tick = () => new Promise((r) => setTimeout(r, 5));

describe('SyncedDoc', () => {
  it('sends a local change as an update that converges on the peer', async () => {
    const { a, b, outA } = pair();
    a.transact((doc) => doc.getArray<string>('messages').push(['hello']));
    await tick();
    expect(outA).toHaveLength(1);
    expect(outA[0][0]).toBe(SYNC_UPDATE);
    b.receive(outA[0]);
    expect(b.doc.getArray<string>('messages').toArray()).toEqual(['hello']);
  });

  it('does not echo remote updates back', async () => {
    const { a, b, outA, outB } = pair();
    a.transact((doc) => doc.getMap('m').set('k', 1));
    await tick();
    b.receive(outA[0]);
    await tick();
    expect(outB).toHaveLength(0);
  });

  it('batches edits within the window into one update', async () => {
    const { a, outA } = pair(50);
    for (let i = 0; i < 5; i++) a.transact((doc) => doc.getArray<number>('n').push([i]));
    await new Promise((r) => setTimeout(r, 80));
    expect(outA).toHaveLength(1);
  });

  it('catches a late joiner up through state vectors', async () => {
    const { a, b, outA } = pair();
    a.transact((doc) => doc.getArray<string>('history').push(['one', 'two', 'three']));
    await tick();
    // B was away. It asks for what it is missing, with its own state vector.
    const request = withTag(SYNC_STATE_VECTOR, b.stateVector());
    const reply = withTag(SYNC_UPDATE, a.diffFor(request.subarray(1)));
    b.receive(reply);
    expect(b.doc.getArray<string>('history').toArray()).toEqual(['one', 'two', 'three']);
    expect(outA.length).toBeGreaterThan(0);
  });

  it('rejects unknown sync tags', () => {
    const { b } = pair();
    expect(() => b.receive(new Uint8Array([9, 1, 2]))).toThrow(/unknown sync tag/);
  });
});
