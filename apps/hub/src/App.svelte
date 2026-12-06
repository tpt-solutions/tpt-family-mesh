<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { onMount } from 'svelte';
  import QRCode from 'qrcode';
  import QrScanner from 'qr-scanner';
  import qrWorkerUrl from 'qr-scanner/qr-scanner-worker.min.js?url';
  import { mesh, type Snapshot } from './lib/mesh';
  import { settings } from './lib/store';

  // The scanner worker is served from our own origin, so the PWA needs no CDN.
  QrScanner.WORKER_PATH = qrWorkerUrl;

  let view = $state<Snapshot | null>(null);
  let peerName = $state(settings.peerId);
  let familyKey = $state(settings.familyKey);
  let inviteIn = $state('');
  let replyIn = $state('');
  let chatText = $state('');
  let busy = $state(false);
  let scanTarget = $state<'accept' | 'complete' | null>(null);
  let videoEl = $state<HTMLVideoElement | undefined>(undefined);

  // While a scan is open, the camera runs and the first code read fills the
  // matching box. Leaving the scan (cancel, success, or teardown) stops the camera.
  $effect(() => {
    const el = videoEl;
    const target = scanTarget;
    if (!el || !target) return;
    const scanner = new QrScanner(
      el,
      (result) => {
        if (target === 'accept') inviteIn = result.data;
        else replyIn = result.data;
        scanTarget = null;
      },
      { returnDetailedScanResult: true, highlightScanRegion: true, highlightCodeOutline: true },
    );
    scanner.start().catch((err) => {
      scanTarget = null;
      mesh.notify(`Camera unavailable: ${String(err instanceof Error ? err.message : err)}`);
    });
    return () => scanner.destroy();
  });

  onMount(() => {
    const unsubscribe = mesh.subscribe((s) => (view = s));
    mesh.init().catch((err) => alert(`Startup failed: ${String(err)}`));
    // Opening an invite link (…/#join=…) pre-fills the accept box.
    if (location.hash.startsWith('#join=')) inviteIn = location.href;
    return unsubscribe;
  });

  function qr(text: string): Promise<string> {
    return QRCode.toDataURL(text, { margin: 1, width: 240 });
  }

  async function run(action: () => Promise<void>): Promise<void> {
    busy = true;
    try {
      await action();
    } catch (err) {
      mesh.notify(String(err instanceof Error ? err.message : err));
    } finally {
      busy = false;
    }
  }

  function connectHub(e: SubmitEvent): void {
    e.preventDefault();
    mesh.connectHub(peerName.trim(), familyKey.trim());
  }

  function sendChat(e: SubmitEvent): void {
    e.preventDefault();
    mesh.sendChat(chatText);
    chatText = '';
  }
</script>

<main>
  <header>
    <h1>TPT Family Hub</h1>
    {#if view}
      <p class="muted" data-testid="fingerprint">
        {view.ready ? `This device: ${view.identityFingerprint}` : 'Starting…'}
      </p>
    {/if}
  </header>

  {#if view?.notice}
    <p class="notice" role="status" data-testid="notice">{view.notice}</p>
  {/if}

  {#if view}
    <section aria-labelledby="hub-heading">
      <h2 id="hub-heading">Hub Mode</h2>
      <form onsubmit={connectHub}>
        <label>
          Your name on this network
          <input data-testid="peer-name" bind:value={peerName} autocomplete="off" required pattern="[A-Za-z0-9_-]{'{1,64}'}" />
        </label>
        <label>
          Family key
          <input data-testid="family-key" type="password" bind:value={familyKey} autocomplete="off" required />
        </label>
        <button type="submit" data-testid="connect-hub">Connect to hub</button>
      </form>
      <p data-testid="hub-status">Hub: {view.hub}</p>
      {#if view.hub === 'online'}
        <ul data-testid="hub-peers">
          {#each view.hubPeers as p (p)}
            <li>
              {p}
              <button disabled={busy} data-testid="call-peer" onclick={() => run(() => mesh.callHubPeer(p))}>Call</button>
            </li>
          {:else}
            <li class="muted">No other devices online.</li>
          {/each}
        </ul>
      {/if}
    </section>

    <section aria-labelledby="p2p-heading">
      <h2 id="p2p-heading">Direct link (no hub)</h2>
      <button disabled={busy} data-testid="create-invite" onclick={() => run(() => mesh.createInvite())}>
        Create invite
      </button>
      {#if view.invite}
        <div class="share">
          <textarea readonly rows="3" data-testid="invite-link" value={view.invite}></textarea>
          {#await qr(view.invite) then src}
            <img alt="QR code for the invite link" src={src} width="240" height="240" data-testid="invite-qr" />
          {/await}
        </div>
      {/if}

      <form onsubmit={(e) => { e.preventDefault(); run(() => mesh.acceptInvite(inviteIn)); }}>
        <label>
          Paste an invite link
          <textarea rows="3" data-testid="accept-invite-input" bind:value={inviteIn}></textarea>
        </label>
        <button type="submit" disabled={busy} data-testid="accept-invite">Accept invite</button>
        <button type="button" disabled={busy || scanTarget !== null} data-testid="scan-invite" onclick={() => (scanTarget = 'accept')}>Scan invite QR</button>
      </form>
      {#if scanTarget === 'accept'}
        <div class="scan">
          <video bind:this={videoEl} playsinline muted data-testid="scan-video" aria-label="Camera preview for scanning an invite"></video>
          <button type="button" onclick={() => (scanTarget = null)}>Cancel scan</button>
        </div>
      {/if}
      {#if view.reply}
        <div class="share">
          <textarea readonly rows="3" data-testid="reply-link" value={view.reply}></textarea>
          {#await qr(view.reply) then src}
            <img alt="QR code for the reply link" src={src} width="240" height="240" data-testid="reply-qr" />
          {/await}
        </div>
      {/if}

      <form onsubmit={(e) => { e.preventDefault(); run(() => mesh.completeInvite(replyIn)); }}>
        <label>
          Paste the reply link
          <textarea rows="3" data-testid="complete-input" bind:value={replyIn}></textarea>
        </label>
        <button type="submit" disabled={busy} data-testid="complete-invite">Finish connection</button>
        <button type="button" disabled={busy || scanTarget !== null} data-testid="scan-reply" onclick={() => (scanTarget = 'complete')}>Scan reply QR</button>
      </form>
      {#if scanTarget === 'complete'}
        <div class="scan">
          <video bind:this={videoEl} playsinline muted data-testid="scan-video" aria-label="Camera preview for scanning a reply"></video>
          <button type="button" onclick={() => (scanTarget = null)}>Cancel scan</button>
        </div>
      {/if}
    </section>

    {#if view.approvals.length > 0}
      <section aria-labelledby="approve-heading">
        <h2 id="approve-heading">Approve a new device</h2>
        <p class="muted">Check that this code matches on the other device before you approve.</p>
        <ul>
          {#each view.approvals as a (a.linkId)}
            <li data-testid="approval">
              <strong>{a.label}</strong>
              <code data-testid="approval-code">{a.remoteHex.slice(0, 16)}</code>
              <button data-testid="approve" onclick={() => mesh.approve(a.linkId)}>Approve</button>
              <button data-testid="reject" onclick={() => mesh.reject(a.linkId)}>Reject</button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    <section aria-labelledby="links-heading">
      <h2 id="links-heading">Connections</h2>
      <ul data-testid="links">
        {#each view.links as l (l.id)}
          <li>{l.label} <span class="muted">({l.mode}, {l.state})</span></li>
        {:else}
          <li class="muted">None yet.</li>
        {/each}
      </ul>
    </section>

    <section aria-labelledby="chat-heading">
      <h2 id="chat-heading">Chat</h2>
      <ol data-testid="chat-log">
        {#each view.chat as line (line.id)}
          <li class={line.mine ? 'mine' : ''} data-testid="chat-line">
            <strong>{line.from}:</strong> {line.text}
          </li>
        {/each}
      </ol>
      <form onsubmit={sendChat}>
        <input data-testid="chat-input" bind:value={chatText} aria-label="Message" autocomplete="off" />
        <button type="submit" data-testid="chat-send">Send</button>
      </form>
    </section>
  {/if}
</main>

<style>
  :root {
    font-family: system-ui, -apple-system, 'Segoe UI', sans-serif;
    color: #1b1f24;
    background: #f6f8fb;
  }
  main {
    max-width: 720px;
    margin: 0 auto;
    padding: 1rem;
  }
  h1 {
    margin: 0.5rem 0 0;
    font-size: 1.6rem;
    color: #1d4e89;
  }
  h2 {
    font-size: 1.1rem;
    border-bottom: 1px solid #d8dee8;
    padding-bottom: 0.25rem;
  }
  section {
    background: #fff;
    border-radius: 10px;
    padding: 0.75rem 1rem;
    margin: 0.75rem 0;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.05);
  }
  form {
    display: grid;
    gap: 0.5rem;
    margin: 0.5rem 0;
  }
  label {
    display: grid;
    gap: 0.25rem;
    font-size: 0.9rem;
  }
  input,
  textarea {
    font: inherit;
    padding: 0.45rem;
    border: 1px solid #b8c2d1;
    border-radius: 6px;
  }
  textarea {
    font-family: ui-monospace, Consolas, monospace;
    font-size: 0.8rem;
    width: 100%;
    box-sizing: border-box;
  }
  button {
    font: inherit;
    justify-self: start;
    padding: 0.4rem 0.9rem;
    border: 0;
    border-radius: 6px;
    background: #1d4e89;
    color: #fff;
    cursor: pointer;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .share {
    display: grid;
    gap: 0.5rem;
    margin: 0.5rem 0;
    justify-items: start;
  }
  .share textarea {
    width: 100%;
  }
  .scan {
    display: grid;
    gap: 0.5rem;
    margin: 0.5rem 0;
    justify-items: start;
  }
  .scan video {
    width: min(100%, 320px);
    aspect-ratio: 1;
    object-fit: cover;
    border-radius: 0.5rem;
    background: #000;
  }
  .notice {
    background: #fff4d6;
    border: 1px solid #e8c766;
    border-radius: 8px;
    padding: 0.5rem 0.75rem;
  }
  .muted {
    color: #5c6b7f;
    font-size: 0.9rem;
  }
  .mine {
    color: #1d4e89;
  }
  code {
    font-size: 0.85rem;
    margin: 0 0.5rem;
  }
  ol,
  ul {
    padding-left: 1.2rem;
  }
</style>
