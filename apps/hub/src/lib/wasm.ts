// SPDX-License-Identifier: MIT OR Apache-2.0
// Loads the tpt-family-mesh wasm module once. The protocol, Noise, vault and
// Magic Link code all runs in wasm; TypeScript only wires it to the browser.
import init, * as mesh from '../wasm/tpt_family_mesh_wasm';

/** The wasm module namespace, with its classes and functions. */
export type MeshModule = typeof mesh;

let ready: Promise<MeshModule> | undefined;

export function loadMesh(): Promise<MeshModule> {
  ready ??= init().then(() => mesh);
  return ready;
}
