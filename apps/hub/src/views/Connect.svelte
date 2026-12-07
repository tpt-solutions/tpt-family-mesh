<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import QRCode from 'qrcode';
  import QrScanner from 'qr-scanner';
  import { mesh, type Snapshot } from '../lib/mesh';
  import { settings } from '../lib/store';

  let { view }: { view: Snapshot } = $props();

  let peerName = $state(settings.peerId);
  let familyKey = $state(settings.familyKey);
  // Opening an invite link (…/#join=…) pre-fills the accept box.
  let inviteIn = $state(location.hash.startsWith('#join=') ? location.href : '');
  let replyIn = $state('');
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

  const hubFirst = $derived(view.effectiveMode === 'hub');
</script>

{#snippet hubSection()}
  <section aria-labelledby="hub-heading" class="card">
    <h2 id="hub-heading">Hub Mode {view.effectiveMode === 'hub' ? '(suggested)' : ''}</h2>
    <p class="muted">Uses tpt-cortex on this address to find devices, then connects directly.</p>
    <form onsubmit={connectHub}>
      <label>
        Your name on this network
        <input
          data-testid="peer-name"
          bind:value={peerName}
          autocomplete="off"
          required
          pattern="[A-Za-z0-9_\-]{'{1,64}'}"
        />
      </label>
      <label>
        Family key
        <input
          data-testid="family-key"
          type="password"
          bind:value={familyKey}
          autocomplete="off"
          required
        />
      </label>
      <button type="submit" data-testid="connect-hub">Connect to hub</button>
    </form>
    <p data-testid="hub-status">Hub: {view.hub}</p>
    {#if view.hub === 'online'}
      <ul data-testid="hub-peers" class="plain">
        {#each view.hubPeers as p (p)}
          <li>
            {p}
            <button
              disabled={busy}
              data-testid="call-peer"
              onclick={() => run(() => mesh.callHubPeer(p))}>Call</button
            >
          </li>
        {:else}
          <li class="muted">No other devices online.</li>
        {/each}
      </ul>
    {/if}
  </section>
{/snippet}

{#snippet p2pSection()}
  <section aria-labelledby="p2p-heading" class="card">
    <h2 id="p2p-heading">Direct link (no hub)</h2>
    <p class="muted">
      Send an invite link to another device, then send back the reply link it gives you. Either can
      be a QR code.
    </p>
    <button
      disabled={busy}
      data-testid="create-invite"
      onclick={() => run(() => mesh.createInvite())}
    >
      Create invite
    </button>
    {#if view.invite}
      <div class="share">
        <textarea
          readonly
          rows="3"
          data-testid="invite-link"
          value={view.invite}
          aria-label="Invite link"
        ></textarea>
        {#await qr(view.invite) then src}
          <img
            alt="QR code for the invite link"
            {src}
            width="240"
            height="240"
            data-testid="invite-qr"
          />
        {/await}
      </div>
    {/if}

    <form
      onsubmit={(e) => {
        e.preventDefault();
        run(() => mesh.acceptInvite(inviteIn));
      }}
    >
      <label>
        Paste an invite link
        <textarea rows="3" data-testid="accept-invite-input" bind:value={inviteIn}></textarea>
      </label>
      <button type="submit" disabled={busy} data-testid="accept-invite">Accept invite</button>
      <button
        type="button"
        disabled={busy || scanTarget !== null}
        data-testid="scan-invite"
        onclick={() => (scanTarget = 'accept')}>Scan invite QR</button
      >
    </form>
    {#if scanTarget === 'accept'}
      <div class="scan">
        <video
          bind:this={videoEl}
          playsinline
          muted
          data-testid="scan-video"
          aria-label="Camera preview for scanning an invite"
        ></video>
        <button type="button" onclick={() => (scanTarget = null)}>Cancel scan</button>
      </div>
    {/if}

    {#if view.reply}
      <div class="share">
        <textarea
          readonly
          rows="3"
          data-testid="reply-link"
          value={view.reply}
          aria-label="Reply link"
        ></textarea>
        {#await qr(view.reply) then src}
          <img
            alt="QR code for the reply link"
            {src}
            width="240"
            height="240"
            data-testid="reply-qr"
          />
        {/await}
      </div>
    {/if}

    <form
      onsubmit={(e) => {
        e.preventDefault();
        run(() => mesh.completeInvite(replyIn));
      }}
    >
      <label>
        Paste the reply link
        <textarea rows="3" data-testid="complete-input" bind:value={replyIn}></textarea>
      </label>
      <button type="submit" disabled={busy} data-testid="complete-invite">Finish connection</button>
      <button
        type="button"
        disabled={busy || scanTarget !== null}
        data-testid="scan-reply"
        onclick={() => (scanTarget = 'complete')}>Scan reply QR</button
      >
    </form>
    {#if scanTarget === 'complete'}
      <div class="scan">
        <video
          bind:this={videoEl}
          playsinline
          muted
          data-testid="scan-video"
          aria-label="Camera preview for scanning a reply"
        ></video>
        <button type="button" onclick={() => (scanTarget = null)}>Cancel scan</button>
      </div>
    {/if}
  </section>
{/snippet}

<div class="connect">
  {#if hubFirst}
    {@render hubSection()}
    {@render p2pSection()}
  {:else}
    {@render p2pSection()}
    {@render hubSection()}
  {/if}
</div>

<style>
  .connect {
    display: grid;
    gap: 1rem;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 340px), 1fr));
  }
  .card {
    border: 1px solid var(--line);
    border-radius: 0.6rem;
    padding: 1rem;
    background: var(--panel);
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
</style>
