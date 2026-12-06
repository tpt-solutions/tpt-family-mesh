// SPDX-License-Identifier: MIT OR Apache-2.0
import { mount } from 'svelte';
import { registerSW } from 'virtual:pwa-register';
import App from './App.svelte';
import { mesh } from './lib/mesh';

// The service worker caches the app shell and the wasm module, so the app
// opens offline after its first visit. Mesh traffic is never cached.
registerSW({
  immediate: true,
  onNeedRefresh() {
    mesh.notify('A new version is ready. Reload when no call or transfer is running.');
  },
});

const app = mount(App, { target: document.getElementById('app')! });

export default app;
