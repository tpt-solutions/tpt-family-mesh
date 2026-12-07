<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { mesh, type Snapshot } from '../lib/mesh';
  import { AUTO_LOCK_MS } from '../lib/vault';
  import { scoreLabel, type StrengthReport } from '../lib/passphrase';

  let { view }: { view: Snapshot } = $props();

  let pass = $state('');
  let confirm = $state('');
  let error = $state('');
  let working = $state(false);
  let title = $state('');
  let body = $state('');
  let openId = $state<string | undefined>(undefined);
  let strength = $state<StrengthReport | undefined>(undefined);

  // The estimator loads on first use, so the result arrives asynchronously.
  $effect(() => {
    const current = pass;
    if (!current) {
      strength = undefined;
      return;
    }
    let live = true;
    mesh.passphraseStrength(current).then((r) => {
      if (live) strength = r;
    });
    return () => {
      live = false;
    };
  });

  // Depends on the snapshot too, so the open entry closes when the vault locks.
  const opened = $derived(openId && view.vault.unlocked ? mesh.vaultContent(openId) : undefined);

  function setup(e: SubmitEvent): void {
    e.preventDefault();
    error = '';
    if (pass !== confirm) {
      error = 'The two passphrases do not match.';
      return;
    }
    working = true;
    // Let the "working" state paint before the slow key derivation starts.
    // mesh.vaultSetup refuses a passphrase that is not strong enough.
    setTimeout(async () => {
      try {
        await mesh.vaultSetup(pass);
        pass = confirm = '';
      } catch (err) {
        error = String(err instanceof Error ? err.message : err);
      } finally {
        working = false;
      }
    }, 20);
  }

  function unlock(e: SubmitEvent): void {
    e.preventDefault();
    error = '';
    working = true;
    setTimeout(() => {
      try {
        const ok = mesh.vaultUnlock(pass);
        if (ok) pass = '';
        else error = 'That passphrase does not open this vault.';
      } catch (err) {
        error = String(err instanceof Error ? err.message : err);
      } finally {
        working = false;
      }
    }, 20);
  }

  function add(e: SubmitEvent): void {
    e.preventDefault();
    try {
      mesh.vaultAdd(title.trim() || 'Untitled', body);
      title = body = '';
      error = '';
    } catch (err) {
      error = String(err instanceof Error ? err.message : err);
    }
  }

  function toggle(id: string): void {
    openId = openId === id ? undefined : id;
  }

  // Any use of the open vault keeps it unlocked. Idle time locks it.
  function activity(): void {
    if (view.vault.unlocked) mesh.vaultTouch();
  }

  $effect(() => {
    window.addEventListener('pointerdown', activity);
    window.addEventListener('keydown', activity);
    return () => {
      window.removeEventListener('pointerdown', activity);
      window.removeEventListener('keydown', activity);
    };
  });
</script>

<section aria-labelledby="vault-heading" class="app">
  <h2 id="vault-heading">Vault</h2>
  <p class="muted">
    Entries are encrypted on this device with a key from your passphrase. Other devices and the
    stored copy here only hold ciphertext. There is no recovery: if you lose the passphrase, the
    entries cannot be opened.
  </p>
  {#if view.vault.deriveMs !== undefined}
    <p class="muted" data-testid="vault-timing">
      Key derivation took {view.vault.deriveMs} ms on this device.
    </p>
  {/if}

  {#if error}<p class="notice" role="alert" data-testid="vault-error">{error}</p>{/if}

  {#if !view.vault.exists}
    <form onsubmit={setup} class="card">
      <h3>Create the vault</h3>
      <label>
        Passphrase
        <input
          type="password"
          bind:value={pass}
          autocomplete="new-password"
          required
          data-testid="vault-pass"
        />
      </label>
      {#if strength}
        <p class="strength" data-testid="vault-strength">
          Strength: {scoreLabel(strength.score)}{strength.ok ? '' : ` (needs "good" or better)`}
        </p>
        {#each strength.warnings as w (w)}<p class="muted">{w}</p>{/each}
      {/if}
      <label>
        Confirm passphrase
        <input type="password" bind:value={confirm} autocomplete="new-password" required />
      </label>
      <button type="submit" disabled={working}>{working ? 'Deriving key…' : 'Create vault'}</button>
    </form>
  {:else if !view.vault.unlocked}
    <form onsubmit={unlock} class="card">
      <h3>Unlock</h3>
      <label>
        Passphrase
        <input
          type="password"
          bind:value={pass}
          autocomplete="current-password"
          required
          data-testid="vault-unlock-pass"
        />
      </label>
      <button type="submit" disabled={working} data-testid="vault-unlock"
        >{working ? 'Deriving key…' : 'Unlock'}</button
      >
    </form>
  {:else}
    <div class="row">
      <p class="muted">
        Unlocked. It locks after {Math.round(AUTO_LOCK_MS / 60000)} minutes without use.
      </p>
      <button type="button" onclick={() => mesh.vaultLock()} data-testid="vault-lock"
        >Lock now</button
      >
    </div>

    <form onsubmit={add} class="card">
      <h3>New entry</h3>
      <label>
        Title
        <input bind:value={title} data-testid="vault-title" />
      </label>
      <label>
        Content
        <textarea rows="3" bind:value={body} data-testid="vault-body"></textarea>
      </label>
      <button type="submit" data-testid="vault-add">Save entry</button>
    </form>

    <ul class="entries" data-testid="vault-rows">
      {#each view.vault.rows as row (row.id)}
        <li class="entry">
          <button
            type="button"
            class="link"
            onclick={() => toggle(row.id)}
            aria-expanded={openId === row.id}
          >
            {row.title ?? 'Locked entry'}
          </button>
          <button type="button" class="link danger" onclick={() => mesh.vaultRemove(row.id)}
            >Delete</button
          >
          {#if openId === row.id && opened}
            <p class="body">{opened.body}</p>
          {/if}
        </li>
      {:else}
        <li class="muted">No entries yet.</li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .card {
    border: 1px solid var(--line);
    border-radius: 0.6rem;
    padding: 1rem;
    background: var(--panel);
    display: grid;
    gap: 0.6rem;
    max-width: 32rem;
    margin-bottom: 1rem;
  }
  .card h3 {
    margin: 0;
  }
  .row {
    display: flex;
    gap: 1rem;
    align-items: center;
    flex-wrap: wrap;
  }
  .strength {
    font-weight: 600;
  }
  .entries {
    list-style: none;
    padding: 0;
    display: grid;
    gap: 0.5rem;
  }
  .entry {
    display: flex;
    gap: 0.8rem;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .body {
    width: 100%;
    white-space: pre-wrap;
    margin: 0.3rem 0 0;
  }
</style>
