// SPDX-License-Identifier: MIT OR Apache-2.0
import { createHmac } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { hubToken, isChallengeNonce } from '../../src/lib/hubAuth';
import { concat, fromHex, toHex } from '../../src/lib/hex';

const NONCE = 'cd'.repeat(32);

describe('hub registration token (challenge-response)', () => {
  it('matches HMAC-SHA256(key, peer_id || 0x00 || nonce) computed independently by Node', async () => {
    // tpt-cortex verifies exactly this value (decision C2).
    const key = 'ab'.repeat(32);
    const message = Buffer.concat([
      Buffer.from('alice', 'utf8'),
      Buffer.from([0]),
      Buffer.from(NONCE, 'hex'),
    ]);
    const expected = createHmac('sha256', Buffer.from(key, 'hex')).update(message).digest('hex');
    expect(await hubToken(key, 'alice', NONCE)).toBe(expected);
  });

  it('is bound to the peer id', async () => {
    const key = 'ab'.repeat(32);
    expect(await hubToken(key, 'alice', NONCE)).not.toBe(await hubToken(key, 'bob', NONCE));
  });

  it('is bound to the nonce, so a token cannot be replayed on another connection', async () => {
    const key = 'ab'.repeat(32);
    expect(await hubToken(key, 'alice', NONCE)).not.toBe(
      await hubToken(key, 'alice', '00'.repeat(32)),
    );
  });

  it('does not produce the old peer-id-only token', async () => {
    const key = 'ab'.repeat(32);
    const oldToken = createHmac('sha256', Buffer.from(key, 'hex')).update('alice').digest('hex');
    expect(await hubToken(key, 'alice', NONCE)).not.toBe(oldToken);
  });
});

describe('challenge nonce check', () => {
  it('accepts exactly 64 lowercase hex characters', () => {
    expect(isChallengeNonce(NONCE)).toBe(true);
    expect(isChallengeNonce('CD'.repeat(32))).toBe(false);
    expect(isChallengeNonce('cd'.repeat(31))).toBe(false);
    expect(isChallengeNonce(42)).toBe(false);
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
