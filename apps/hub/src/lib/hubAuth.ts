// SPDX-License-Identifier: MIT OR Apache-2.0
// Token for Hub registration (decision C2, challenge-response):
//   hex(HMAC-SHA256(family key, peer id UTF-8 || 0x00 || nonce bytes))
// The nonce is the 32 random bytes tpt-cortex sends at the start of each
// connection, so a captured token cannot be replayed on another connection.
import { fromHex, toHex } from './hex';

export async function hubToken(
  familyKeyHex: string,
  peerId: string,
  nonceHex: string,
): Promise<string> {
  const key = await crypto.subtle.importKey(
    'raw',
    fromHex(familyKeyHex) as BufferSource,
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign'],
  );
  const id = new TextEncoder().encode(peerId);
  const nonce = fromHex(nonceHex);
  const message = new Uint8Array(id.length + 1 + nonce.length);
  message.set(id, 0);
  message[id.length] = 0;
  message.set(nonce, id.length + 1);
  const sig = await crypto.subtle.sign('HMAC', key, message);
  return toHex(new Uint8Array(sig));
}

/** A challenge nonce is exactly 32 bytes, as 64 lowercase hex characters. */
export function isChallengeNonce(nonceHex: unknown): nonceHex is string {
  return typeof nonceHex === 'string' && /^[0-9a-f]{64}$/.test(nonceHex);
}
