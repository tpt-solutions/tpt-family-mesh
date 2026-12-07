// SPDX-License-Identifier: MIT OR Apache-2.0
// Writes a Yjs document state to the core crate's fixtures, so the Rust side
// (yrs) can check that it reads what the browser (Yjs) writes. Run after
// changing the document shape: node scripts/make-yjs-fixture.mjs
import { writeFile, mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import * as Y from 'yjs';

const doc = new Y.Doc();
doc.transact(() => {
  doc.getArray('messages').push(['hello from js', 'second line']);
  doc.getMap('lists').set('groceries', 'oat milk');
});
const dir = fileURLToPath(
  new URL('../../../crates/tpt-family-mesh-core/tests/fixtures/yjs/', import.meta.url),
);
await mkdir(dir, { recursive: true });
await writeFile(dir + 'js-state.bin', Y.encodeStateAsUpdate(doc));
console.log('wrote', dir + 'js-state.bin');
