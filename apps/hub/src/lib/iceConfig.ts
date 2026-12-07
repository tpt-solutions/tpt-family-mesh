// SPDX-License-Identifier: MIT OR Apache-2.0
// ICE server configuration for WebRTC (decision D3). TURN is not bundled.
// A family that needs a relay runs its own coturn and enters the servers here.
// The value is a JSON array in the same shape as RTCConfiguration.iceServers.

export interface IceParse {
  servers: RTCIceServer[];
  error?: string;
}

const URL_SCHEME = /^(stuns?|turns?):/i;

/** Parse and check the stored ICE configuration. Empty text means no servers. */
export function parseIceServers(text: string): IceParse {
  const trimmed = text.trim();
  if (trimmed === '') return { servers: [] };

  let data: unknown;
  try {
    data = JSON.parse(trimmed);
  } catch {
    return { servers: [], error: 'Not valid JSON.' };
  }
  if (!Array.isArray(data)) return { servers: [], error: 'Expected a JSON array.' };

  const servers: RTCIceServer[] = [];
  for (const [i, entry] of data.entries()) {
    if (typeof entry !== 'object' || entry === null) {
      return { servers: [], error: `Entry ${i + 1} is not an object.` };
    }
    const { urls, username, credential } = entry as Record<string, unknown>;
    const list = typeof urls === 'string' ? [urls] : urls;
    if (!Array.isArray(list) || list.length === 0) {
      return { servers: [], error: `Entry ${i + 1} needs a "urls" string or array.` };
    }
    for (const url of list) {
      if (typeof url !== 'string' || !URL_SCHEME.test(url)) {
        return {
          servers: [],
          error: `Entry ${i + 1} has a URL that is not stun:, turn: or turns:.`,
        };
      }
    }
    const isTurn = list.some((u) => /^turns?:/i.test(u as string));
    if (username !== undefined && typeof username !== 'string') {
      return { servers: [], error: `Entry ${i + 1} has a non-text username.` };
    }
    if (credential !== undefined && typeof credential !== 'string') {
      return { servers: [], error: `Entry ${i + 1} has a non-text credential.` };
    }
    if (isTurn && (typeof username !== 'string' || typeof credential !== 'string')) {
      return { servers: [], error: `Entry ${i + 1} is TURN and needs a username and credential.` };
    }
    servers.push({
      urls: list as string[],
      ...(typeof username === 'string' ? { username } : {}),
      ...(typeof credential === 'string' ? { credential } : {}),
    });
  }
  return { servers };
}
