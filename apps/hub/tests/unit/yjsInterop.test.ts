// SPDX-License-Identifier: MIT OR Apache-2.0
// The yrs side (Rust core) writes yrs-state.bin when its interop test runs.
// This test checks that Yjs reads it, so both directions are covered.
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as Y from 'yjs';
import { describe, expect, it } from 'vitest';

const dir = fileURLToPath(
  new URL('../../../../crates/tpt-family-mesh-core/tests/fixtures/yjs/', import.meta.url),
);

describe('Yjs and yrs interoperate', () => {
  // Skipped, and reported as skipped, until the Rust test has written the file.
  it.skipIf(!existsSync(dir + 'yrs-state.bin'))(
    'reads the yrs state written by the Rust interop test',
    () => {
      const file = dir + 'yrs-state.bin';
      const doc = new Y.Doc();
      Y.applyUpdate(doc, new Uint8Array(readFileSync(file)));
      expect(doc.getArray('messages').toArray()).toEqual(['hello from yrs']);
      expect(doc.getMap('lists').get('groceries')).toBe('oat milk from yrs');
    },
  );
});
