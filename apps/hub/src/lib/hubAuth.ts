// SPDX-License-Identifier: MIT OR Apache-2.0
// Token for Hub registration (decision D6): hex(HMAC-SHA256(family key, peer id)).
import { fromHex, toHex } from './hex';

export async function hubToken(familyKeyHex: string, peerId: string): Promise<string> {
  const key = await crypto.subtle.importKey(
    'raw',
    fromHex(familyKeyHex) as BufferSource,
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign'],
  );
  const sig = await crypto.subtle.sign('HMAC', key, new TextEncoder().encode(peerId));
  return toHex(new Uint8Array(sig));
}
