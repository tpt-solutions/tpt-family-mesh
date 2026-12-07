<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { mesh, type Snapshot } from '../lib/mesh';
  import { MAX_PHOTO_BYTES } from '../lib/logic';

  let { view }: { view: Snapshot } = $props();
  let busy = $state(false);
  let error = $state('');

  async function pick(e: Event): Promise<void> {
    const input = e.currentTarget as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = '';
    if (files.length === 0) return;
    busy = true;
    error = '';
    try {
      for (const file of files) await mesh.importPhoto(file);
    } catch (err) {
      error = String(err instanceof Error ? err.message : err);
    } finally {
      busy = false;
    }
  }

  function fetchFull(id: string): void {
    error = '';
    try {
      mesh.fetchPhoto(id);
    } catch (err) {
      error = String(err instanceof Error ? err.message : err);
    }
  }

  function label(state: string): string {
    switch (state) {
      case 'owned':
        return 'Full size on this device';
      case 'ready':
        return 'Full size loaded';
      case 'fetching':
        return 'Getting full size from a family device…';
      default:
        return 'Thumbnail only';
    }
  }
</script>

<section aria-labelledby="album-heading" class="app">
  <h2 id="album-heading">Album</h2>
  <p class="muted">
    Photos are re-encoded before sharing, which removes location and other EXIF data. Limit {Math.round(
      MAX_PHOTO_BYTES / (1024 * 1024),
    )} MB per photo.
  </p>
  <label class="import">
    <span>Add photos</span>
    <input
      type="file"
      accept="image/*"
      multiple
      onchange={pick}
      disabled={busy}
      data-testid="album-input"
    />
  </label>
  {#if busy}<p class="muted" role="status">Preparing photos…</p>{/if}
  {#if error}<p class="notice" role="alert">{error}</p>{/if}

  <ul class="grid" data-testid="album-grid">
    {#each view.photos as photo (photo.id)}
      {@const full = view.fullSize[photo.id]}
      <li class="photo" data-testid="photo">
        <img src={photo.thumb} alt={photo.name} width="256" height="256" loading="lazy" />
        <div class="meta">
          <strong>{photo.name}</strong>
          <span class="muted">{photo.width} × {photo.height}, from {photo.device.slice(0, 8)}</span>
          <span class="state" data-testid="photo-state">{label(full?.state ?? 'none')}</span>
        </div>
        {#if full?.url}
          <a href={full.url} target="_blank" rel="noopener" data-testid="photo-full"
            >Open full size</a
          >
        {:else if full?.state === 'none' || full === undefined}
          <button type="button" onclick={() => fetchFull(photo.id)} data-testid="photo-fetch"
            >Get full size</button
          >
        {/if}
      </li>
    {:else}
      <li class="muted">No photos yet.</li>
    {/each}
  </ul>
</section>

<style>
  .import {
    display: grid;
    gap: 0.4rem;
    margin: 0.5rem 0 1rem;
  }
  .grid {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 1rem;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 200px), 1fr));
  }
  .photo {
    display: grid;
    gap: 0.5rem;
    align-content: start;
    border: 1px solid var(--line);
    border-radius: 0.6rem;
    padding: 0.6rem;
    background: var(--panel);
  }
  .photo img {
    width: 100%;
    height: auto;
    border-radius: 0.4rem;
    background: var(--line);
  }
  .meta {
    display: grid;
    gap: 0.2rem;
    font-size: 0.9rem;
  }
  .state {
    font-size: 0.8rem;
    color: var(--accent);
  }
</style>
