// SPDX-License-Identifier: MIT OR Apache-2.0
// Pure decisions, kept free of browser APIs so they can be unit-tested.

export type DeliveryState = 'sent' | 'delivered' | 'read';

/**
 * Delivery state of one of my messages, from receipts written by other devices.
 * `receipts` maps device id to what that device reported.
 */
export function deliveryState(receipts: Record<string, 'delivered' | 'read'>): DeliveryState {
  const values = Object.values(receipts);
  if (values.includes('read')) return 'read';
  if (values.includes('delivered')) return 'delivered';
  return 'sent';
}

export type KeyCheck = { kind: 'new' } | { kind: 'same' } | { kind: 'changed'; previous: string };

/**
 * Compare the key a peer just proved with the key last approved under its label.
 * A label with no record is new. Without a label, there is nothing to compare.
 */
export function checkLabelKey(
  known: Record<string, string>,
  label: string | undefined,
  hex: string,
): KeyCheck {
  if (!label) return { kind: 'new' };
  const previous = known[label];
  if (previous === undefined) return { kind: 'new' };
  if (previous === hex) return { kind: 'same' };
  return { kind: 'changed', previous };
}

/** A peer is online when its last heartbeat is recent enough. */
export function isOnline(
  lastSeenMs: number | undefined,
  nowMs: number,
  timeoutMs: number,
): boolean {
  return lastSeenMs !== undefined && nowMs - lastSeenMs <= timeoutMs;
}

/** Keep the editing hints that are still fresh. */
export function freshEditors<T extends { at: number }>(
  hints: Map<string, T>,
  nowMs: number,
  ttlMs: number,
): T[] {
  const out: T[] = [];
  for (const [key, hint] of hints) {
    if (nowMs - hint.at > ttlMs) hints.delete(key);
    else out.push(hint);
  }
  return out;
}

/** Format an entry for a locked vault row. Never shows content. */
export function vaultRowLabel(unlocked: boolean, title?: string): string {
  return unlocked && title ? title : 'Locked entry';
}

/** Largest album photo accepted for import, in bytes. */
export const MAX_PHOTO_BYTES = 20 * 1024 * 1024;

export function checkPhotoSize(bytes: number): string | undefined {
  if (bytes <= 0) return 'That file is empty.';
  if (bytes > MAX_PHOTO_BYTES) return 'Photos over 20 MB are not sent to other devices.';
  return undefined;
}
