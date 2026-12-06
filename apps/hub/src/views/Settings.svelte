<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { mesh, type Snapshot } from '../lib/mesh';
  import type { HubMode } from '../lib/store';

  let { view }: { view: Snapshot } = $props();

  function setMode(e: Event): void {
    mesh.setMode((e.currentTarget as HTMLInputElement).value as HubMode);
  }

  function short(hex: string): string {
    return `${hex.slice(0, 8)}…${hex.slice(-4)}`;
  }
</script>

<section aria-labelledby="settings-heading" class="app">
  <h2 id="settings-heading">Settings</h2>

  <fieldset class="card">
    <legend>Connection mode</legend>
    <p class="muted">
      Automatic uses Hub Mode when tpt-cortex answers on this address, and P2P otherwise.
      Changing the mode does not drop devices that are already connected.
    </p>
    <p data-testid="mode-indicator">
      Current: <strong>{view.effectiveMode === 'hub' ? 'Hub' : 'P2P'}</strong>
      {#if view.mode === 'auto'}(automatic){/if}
      · Hub reachable: {view.hubReachable === undefined ? 'checking' : view.hubReachable ? 'yes' : 'no'}
    </p>
    {#each [['auto', 'Automatic'], ['hub', 'Hub Mode'], ['p2p', 'P2P only']] as [value, text] (value)}
      <label class="radio">
        <input type="radio" name="mode" {value} checked={view.mode === value} onchange={setMode} data-testid={`mode-${value}`} />
        {text}
      </label>
    {/each}
  </fieldset>

  <section class="card" aria-labelledby="peers-heading">
    <h3 id="peers-heading">Connected devices</h3>
    <ul class="plain" data-testid="presence-list">
      {#each view.presence as p (p.id)}
        <li>
          {p.label}: <span data-testid="presence-state">{p.online ? 'online' : 'no heartbeat'}</span>
        </li>
      {:else}
        <li class="muted">No connected devices.</li>
      {/each}
    </ul>
  </section>

  <section class="card" aria-labelledby="trust-heading">
    <h3 id="trust-heading">Trusted devices</h3>
    <p class="muted">A device is trusted by its key. Revoking a key removes it and drops any live link using it.</p>
    <ul class="plain" data-testid="trust-list">
      {#each view.trusted as t (t.hex)}
        <li class="trust">
          <span>{t.label ?? 'Unnamed device'} <code>{short(t.hex)}</code></span>
          <button type="button" class="danger" onclick={() => mesh.revoke(t.hex)} data-testid="trust-revoke">Revoke</button>
        </li>
      {:else}
        <li class="muted">No devices approved yet.</li>
      {/each}
    </ul>
  </section>

  <section class="card" aria-labelledby="device-heading">
    <h3 id="device-heading">This device</h3>
    <p>Fingerprint: <code>{view.identityFingerprint}</code></p>
    <p class="muted">The device key lives in this browser's storage. Clearing site data creates a new device that must be approved again.</p>
  </section>
</section>

<style>
  .card {
    border: 1px solid var(--line);
    border-radius: 0.6rem;
    padding: 1rem;
    background: var(--panel);
    margin: 0 0 1rem;
  }
  .card h3 {
    margin-top: 0;
  }
  .radio {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    margin: 0.3rem 0;
  }
  .trust {
    display: flex;
    justify-content: space-between;
    gap: 0.5rem;
    align-items: center;
    flex-wrap: wrap;
    padding: 0.2rem 0;
  }
</style>
