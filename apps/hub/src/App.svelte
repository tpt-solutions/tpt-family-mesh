<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { onMount } from 'svelte';
  import { mesh, type Snapshot } from './lib/mesh';
  import Connect from './views/Connect.svelte';
  import Chat from './views/Chat.svelte';
  import Lists from './views/Lists.svelte';
  import Calendar from './views/Calendar.svelte';
  import Album from './views/Album.svelte';
  import Vault from './views/Vault.svelte';
  import Settings from './views/Settings.svelte';

  type Tab = 'connect' | 'chat' | 'lists' | 'calendar' | 'album' | 'vault' | 'settings';
  const tabs: { id: Tab; label: string }[] = [
    { id: 'connect', label: 'Connect' },
    { id: 'chat', label: 'Chat' },
    { id: 'lists', label: 'Lists' },
    { id: 'calendar', label: 'Calendar' },
    { id: 'album', label: 'Album' },
    { id: 'vault', label: 'Vault' },
    { id: 'settings', label: 'Settings' },
  ];

  let view = $state<Snapshot | null>(null);
  let tab = $state<Tab>('connect');

  onMount(() => {
    const unsubscribe = mesh.subscribe((s) => (view = s));
    mesh.init().catch((err) => mesh.notify(`Startup failed: ${String(err)}`));
    return unsubscribe;
  });

  const readyCount = $derived(view ? view.links.filter((l) => l.state === 'ready').length : 0);

  function stateText(state: string): string {
    switch (state) {
      case 'awaiting-approval':
        return 'waiting for approval';
      case 'handshaking':
        return 'securing';
      default:
        return state;
    }
  }
</script>

<a class="skip" href="#main">Skip to content</a>

<header class="top">
  <h1>TPT Family Hub</h1>
  {#if view}
    <p class="muted" data-testid="fingerprint">
      {view.ready ? `This device: ${view.identityFingerprint}` : 'Starting…'}
    </p>
    <p class="mode" data-testid="mode-badge" aria-live="polite">
      {view.effectiveMode === 'hub' ? 'Hub Mode' : 'P2P Mode'} · {readyCount} connected
    </p>
  {/if}
</header>

{#if view}
  {#if view.notice}
    <p class="notice" role="status" data-testid="notice">{view.notice}</p>
  {/if}

  {#each view.approvals as a (a.linkId)}
    <section class="approval" data-testid="approval" aria-labelledby={`approve-${a.linkId}`}>
      <h2 id={`approve-${a.linkId}`}>Approve {a.label}?</h2>
      <p>Check that this code matches the one on the other device:</p>
      <p class="code"><code>{a.remoteHex}</code></p>
      {#if a.changedFrom}
        <p class="warn" role="alert" data-testid="key-changed">
          This name was used before with a different key. Approve only if you expected a new device
          or reinstall.
        </p>
      {/if}
      <div class="actions">
        <button type="button" data-testid="approve" onclick={() => mesh.approve(a.linkId)}
          >Approve</button
        >
        <button
          type="button"
          class="danger"
          data-testid="reject"
          onclick={() => mesh.reject(a.linkId)}>Reject</button
        >
      </div>
    </section>
  {/each}

  <ul class="links" data-testid="links" aria-label="Device links">
    {#each view.links as l (l.id)}
      <li>
        <span>{l.label}</span>
        <span class="muted">{l.mode === 'hub' ? 'via hub' : 'direct'}</span>
        <span class="state" class:good={l.state === 'ready'}>{stateText(l.state)}</span>
        {#if l.state === 'ready' && !l.online}<span class="warn-text">no heartbeat</span>{/if}
      </li>
    {:else}
      <li class="muted">No device links yet.</li>
    {/each}
  </ul>

  <nav aria-label="Apps">
    <ul class="tabs">
      {#each tabs as t (t.id)}
        <li>
          <button
            type="button"
            data-testid={`tab-${t.id}`}
            aria-current={tab === t.id ? 'page' : undefined}
            class:active={tab === t.id}
            onclick={() => (tab = t.id)}>{t.label}</button
          >
        </li>
      {/each}
    </ul>
  </nav>

  <main id="main" tabindex="-1">
    {#if tab === 'connect'}<Connect {view} />{/if}
    {#if tab === 'chat'}<Chat {view} />{/if}
    {#if tab === 'lists'}<Lists {view} />{/if}
    {#if tab === 'calendar'}<Calendar {view} />{/if}
    {#if tab === 'album'}<Album {view} />{/if}
    {#if tab === 'vault'}<Vault {view} />{/if}
    {#if tab === 'settings'}<Settings {view} />{/if}
  </main>
{:else}
  <p class="muted">Starting…</p>
{/if}

<style>
  :global(:root) {
    --bg: #f6f7f9;
    --panel: #ffffff;
    --line: #d7dce3;
    --text: #1c2430;
    --muted: #5b6573;
    --accent: #1d4e89;
    --mine: #e3eefc;
    --warn: #8a4b00;
    --danger: #a11d1d;
    color-scheme: light dark;
  }
  @media (prefers-color-scheme: dark) {
    :global(:root) {
      --bg: #14171c;
      --panel: #1d222a;
      --line: #343c48;
      --text: #e6eaf0;
      --muted: #9aa5b4;
      --accent: #8ab4f0;
      --mine: #253652;
      --warn: #f0c27a;
      --danger: #f08a8a;
    }
  }
  :global(body) {
    margin: 0;
    font-family: system-ui, sans-serif;
    background: var(--bg);
    color: var(--text);
    line-height: 1.45;
  }
  :global(button),
  :global(input),
  :global(textarea),
  :global(select) {
    font: inherit;
    color: inherit;
    padding: 0.45rem 0.7rem;
    border-radius: 0.45rem;
    border: 1px solid var(--line);
    background: var(--panel);
    min-height: 2.5rem;
    box-sizing: border-box;
  }
  :global(button) {
    cursor: pointer;
    background: var(--accent);
    color: #fff;
    border-color: transparent;
  }
  :global(button:disabled) {
    opacity: 0.6;
    cursor: default;
  }
  :global(button.link) {
    background: none;
    color: var(--accent);
    padding: 0.2rem 0.3rem;
    min-height: 0;
    border: none;
    text-decoration: underline;
  }
  :global(button.danger) {
    background: var(--danger);
  }
  :global(button.link.danger) {
    background: none;
    color: var(--danger);
  }
  :global(:focus-visible) {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  :global(label) {
    display: grid;
    gap: 0.25rem;
    font-size: 0.95rem;
  }
  :global(.plain) {
    list-style: none;
    padding: 0;
  }
  :global(.muted) {
    color: var(--muted);
  }
  :global(.notice) {
    background: var(--panel);
    border: 1px solid var(--line);
    border-left: 4px solid var(--accent);
    padding: 0.6rem 0.8rem;
    border-radius: 0.4rem;
  }
  :global(.app > h2) {
    margin-top: 0.5rem;
  }
  :global(.sr-only) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }
  .skip {
    position: absolute;
    left: -9999px;
  }
  .skip:focus {
    left: 1rem;
    top: 1rem;
    background: var(--panel);
    color: var(--text);
    padding: 0.4rem 0.6rem;
    z-index: 10;
  }
  main {
    margin: 1rem auto 3rem;
    padding: 0 1rem;
    max-width: 64rem;
  }
  .top {
    max-width: 64rem;
    margin: 0 auto;
    padding: 1rem 1rem 0;
  }
  .top h1 {
    margin: 0;
    font-size: 1.5rem;
  }
  .top p {
    margin: 0.2rem 0;
    font-size: 0.9rem;
    word-break: break-all;
  }
  .mode {
    font-weight: 600;
    color: var(--accent);
  }
  .approval {
    max-width: 64rem;
    margin: 1rem auto 0;
    padding: 0.9rem 1rem;
    background: var(--panel);
    border: 2px solid var(--accent);
    border-radius: 0.6rem;
  }
  .approval h2 {
    margin: 0 0 0.4rem;
    font-size: 1.1rem;
  }
  .approval .code code {
    word-break: break-all;
  }
  .warn {
    color: var(--warn);
    font-weight: 600;
  }
  .warn-text {
    color: var(--warn);
    font-size: 0.85rem;
  }
  .actions {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }
  .links {
    list-style: none;
    padding: 0;
    max-width: 64rem;
    margin: 1rem auto 0;
    padding-inline: 1rem;
    display: grid;
    gap: 0.25rem;
    font-size: 0.95rem;
  }
  .links li {
    display: flex;
    gap: 0.6rem;
    flex-wrap: wrap;
    align-items: baseline;
  }
  .state.good {
    color: var(--accent);
    font-weight: 600;
  }
  .tabs {
    list-style: none;
    padding: 0.5rem 1rem;
    margin: 0.75rem auto 0;
    max-width: 64rem;
    display: flex;
    gap: 0.4rem;
    flex-wrap: wrap;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    background: var(--panel);
    color: var(--text);
    border: 1px solid var(--line);
  }
  .tabs button.active,
  .tabs button[aria-current='page'] {
    background: var(--accent);
    color: #fff;
    border-color: transparent;
  }
  :global(section.app) {
    display: block;
  }
  @media (max-width: 520px) {
    .top h1 {
      font-size: 1.25rem;
    }
    .tabs button {
      flex: 1 1 auto;
    }
  }
</style>
