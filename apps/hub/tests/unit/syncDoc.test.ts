// SPDX-License-Identifier: MIT OR Apache-2.0
// Two Yjs documents exchanging SyncMsg payloads, the way two devices do.
import { afterEach, describe, expect, it, vi } from 'vitest';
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

// The real per-channel windows from spec 8, checked to the millisecond.
describe('SyncedDoc batching windows (fake clock)', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it.each([
    ['lists', 50],
    ['calendar', 500],
  ])('%s holds an edit for exactly its window', (_name, windowMs) => {
    vi.useFakeTimers();
    const out: Uint8Array[] = [];
    const doc = new SyncedDoc(1, windowMs, (p) => out.push(p));
    doc.transact((d) => d.getArray<string>('x').push(['edit']));

    vi.advanceTimersByTime(windowMs - 1);
    expect(out).toHaveLength(0);

    vi.advanceTimersByTime(1);
    expect(out).toHaveLength(1);
  });

  it('edits made during one window leave as a single update', () => {
    vi.useFakeTimers();
    const out: Uint8Array[] = [];
    const doc = new SyncedDoc(1, 50, (p) => out.push(p));
    doc.transact((d) => d.getArray<number>('x').push([1]));
    vi.advanceTimersByTime(30);
    doc.transact((d) => d.getArray<number>('x').push([2]));
    vi.advanceTimersByTime(19);
    expect(out).toHaveLength(0);
    vi.advanceTimersByTime(1);
    expect(out).toHaveLength(1);
  });

  it('chat (window 0) sends on the next timer tick, not later', () => {
    vi.useFakeTimers();
    const out: Uint8Array[] = [];
    const doc = new SyncedDoc(1, 0, (p) => out.push(p));
    doc.transact((d) => d.getArray<string>('x').push(['hi']));
    vi.advanceTimersByTime(0);
    expect(out).toHaveLength(1);
  });
});
