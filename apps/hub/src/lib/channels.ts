// SPDX-License-Identifier: MIT OR Apache-2.0
// Mesh channel map (spec 4) and the payload tags the PWA uses on top of it.
// Frames on a channel carry one of the tags below as their first byte.

export const SYSTEM_CHANNEL = 0;
export const CHAT_CHANNEL = 1;
export const VAULT_CHANNEL = 2;
export const LISTS_CHANNEL = 3;
export const CALENDAR_CHANNEL = 4;
export const ALBUM_CHANNEL = 5;
export const BLOB_FIRST_CHANNEL = 6;
export const BLOB_LAST_CHANNEL = 15;

/** Yjs SyncMsg tags, the same bytes as core `sync::SyncMsg`. */
export const SYNC_STATE_VECTOR = 0x01;
export const SYNC_UPDATE = 0x02;

/** Channel 0: heartbeat, tag and encoding from core presence (wasm encodeHeartbeat). */
export const SYS_HEARTBEAT = 0x03;
/** Channel 0: state-vector request. Payload is [tag, appChannel, ...state vector]. */
export const SYS_SYNC_REQUEST = 0x10;

/** Lists channel: ephemeral "who is editing" hint. Never stored in Yjs. */
export const LISTS_PRESENCE = 0x03;

/** Album channel: request the full-size photo, and retransmit missing blob chunks. */
export const ALBUM_FETCH = 0x30;
export const ALBUM_RETRANSMIT = 0x31;

export const HEARTBEAT_MS = 5_000;
export const PRESENCE_TIMEOUT_MS = 15_000;

/** Which Yjs document each app channel carries, and its batching window (spec 8). */
export const DOC_BATCH_MS: Record<number, number> = {
  [CHAT_CHANNEL]: 0,
  [VAULT_CHANNEL]: 0,
  [LISTS_CHANNEL]: 50,
  [CALENDAR_CHANNEL]: 500,
  [ALBUM_CHANNEL]: 50,
};

export const DOC_CHANNELS = [
  CHAT_CHANNEL,
  VAULT_CHANNEL,
  LISTS_CHANNEL,
  CALENDAR_CHANNEL,
  ALBUM_CHANNEL,
];
