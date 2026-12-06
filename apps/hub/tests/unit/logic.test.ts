// SPDX-License-Identifier: MIT OR Apache-2.0
import { describe, expect, it } from 'vitest';
import {
  checkLabelKey,
  checkPhotoSize,
  deliveryState,
  freshEditors,
  isOnline,
  MAX_PHOTO_BYTES,
  vaultRowLabel,
} from '../../src/lib/logic';

describe('delivery state', () => {
  it('is sent with no receipts, delivered once any device has it, read once any device read it', () => {
    expect(deliveryState({})).toBe('sent');
    expect(deliveryState({ a: 'delivered' })).toBe('delivered');
    expect(deliveryState({ a: 'delivered', b: 'read' })).toBe('read');
  });
});

describe('key continuity for a peer name', () => {
  const known = { alice: 'aa11' };
  it('treats an unknown name or no name as new', () => {
    expect(checkLabelKey(known, 'bob', 'bb22')).toEqual({ kind: 'new' });
    expect(checkLabelKey(known, undefined, 'bb22')).toEqual({ kind: 'new' });
  });
  it('recognises the approved key', () => {
    expect(checkLabelKey(known, 'alice', 'aa11')).toEqual({ kind: 'same' });
  });
  it('flags a different key under a known name', () => {
    expect(checkLabelKey(known, 'alice', 'cc33')).toEqual({ kind: 'changed', previous: 'aa11' });
  });
});

describe('presence', () => {
  it('is online only within the timeout', () => {
    expect(isOnline(undefined, 1000, 15000)).toBe(false);
    expect(isOnline(1000, 15000, 15000)).toBe(true);
    expect(isOnline(1000, 16001, 15000)).toBe(false);
  });

  it('drops editing hints that are older than the ttl', () => {
    const hints = new Map([
      ['a', { name: 'a', at: 9000 }],
      ['b', { name: 'b', at: 1000 }],
    ]);
    const live = freshEditors(hints, 10000, 4000);
    expect(live.map((h) => h.name)).toEqual(['a']);
    expect(hints.has('b')).toBe(false);
  });
});

describe('vault and album guards', () => {
  it('never shows a title while locked', () => {
    expect(vaultRowLabel(false, 'Bank PIN')).toBe('Locked entry');
    expect(vaultRowLabel(true, 'Bank PIN')).toBe('Bank PIN');
  });

  it('rejects empty and oversized photos', () => {
    expect(checkPhotoSize(0)).toBeDefined();
    expect(checkPhotoSize(MAX_PHOTO_BYTES + 1)).toBeDefined();
    expect(checkPhotoSize(1024)).toBeUndefined();
  });
});
