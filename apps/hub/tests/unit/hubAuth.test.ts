// SPDX-License-Identifier: MIT OR Apache-2.0
import { createHmac } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { hubToken } from '../../src/lib/hubAuth';
import { concat, fromHex, toHex } from '../../src/lib/hex';

describe('hub registration token', () => {
  it('matches HMAC-SHA256(key, peer_id) computed independently by Node', async () => {
    // tpt-cortex verifies exactly this value (spec decision D6).
    const key = 'ab'.repeat(32);
    const expected = createHmac('sha256', Buffer.from(key, 'hex')).update('alice').digest('hex');
    expect(await hubToken(key, 'alice')).toBe(expected);
  });

  it('is bound to the peer id', async () => {
    const key = 'ab'.repeat(32);
    expect(await hubToken(key, 'alice')).not.toBe(await hubToken(key, 'bob'));
  });
});

describe('hex helpers', () => {
  it('round-trips bytes', () => {
    const bytes = new Uint8Array([0, 1, 0xab, 0xff]);
    expect(toHex(bytes)).toBe('0001abff');
    expect(fromHex('0001abff')).toEqual(bytes);
  });

  it('rejects odd length and non-hex input', () => {
    expect(() => fromHex('abc')).toThrow();
    expect(() => fromHex('zz')).toThrow();
  });

  it('concatenates', () => {
    expect(toHex(concat(new Uint8Array([1]), new Uint8Array([2, 3])))).toBe('010203');
  });
});
