<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { mesh, type Snapshot } from '../lib/mesh';

  let { view }: { view: Snapshot } = $props();

  type Draft = { id?: string; title: string; start: string; end: string; notes: string };
  const blank = (): Draft => ({ title: '', start: '', end: '', notes: '' });
  let draft = $state<Draft>(blank());
  let error = $state('');

  function save(e: SubmitEvent): void {
    e.preventDefault();
    try {
      mesh.saveEvent(draft);
      draft = blank();
      error = '';
    } catch (err) {
      error = String(err instanceof Error ? err.message : err);
    }
  }

  function edit(ev: Snapshot['events'][number]): void {
    draft = { id: ev.id, title: ev.title, start: ev.start, end: ev.end, notes: ev.notes };
  }

  function format(s: string): string {
    return s.replace('T', ' ');
  }
</script>

<section aria-labelledby="cal-heading" class="app">
  <h2 id="cal-heading">Calendar</h2>
  <form onsubmit={save} class="grid">
    <label>
      Title
      <input data-testid="event-title" bind:value={draft.title} required />
    </label>
    <label>
      Starts
      <input data-testid="event-start" type="datetime-local" bind:value={draft.start} required />
    </label>
    <label>
      Ends
      <input data-testid="event-end" type="datetime-local" bind:value={draft.end} required />
    </label>
    <label class="wide">
      Notes
      <textarea rows="2" bind:value={draft.notes}></textarea>
    </label>
    <div class="actions wide">
      <button type="submit" data-testid="event-save">{draft.id ? 'Save event' : 'Add event'}</button
      >
      {#if draft.id}
        <button type="button" onclick={() => (draft = blank())}>Cancel edit</button>
      {/if}
    </div>
    {#if error}
      <p class="notice wide" role="alert">{error}</p>
    {/if}
  </form>

  <ol class="events" data-testid="event-list">
    {#each view.events as ev (ev.id)}
      <li class="event">
        <div>
          <strong>{ev.title}</strong>
          <div class="muted">{format(ev.start)} to {format(ev.end)}</div>
          {#if ev.notes}<p>{ev.notes}</p>{/if}
        </div>
        <div class="actions">
          <button type="button" onclick={() => edit(ev)}>Edit</button>
          <button type="button" class="danger" onclick={() => mesh.removeEvent(ev.id)}
            >Delete</button
          >
        </div>
      </li>
    {:else}
      <li class="muted">No events yet.</li>
    {/each}
  </ol>
</section>

<style>
  .grid {
    display: grid;
    gap: 0.6rem;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 200px), 1fr));
  }
  .wide {
    grid-column: 1 / -1;
  }
  .actions {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }
  .events {
    list-style: none;
    padding: 0;
    margin: 1rem 0 0;
    display: grid;
    gap: 0.6rem;
  }
  .event {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    flex-wrap: wrap;
    border: 1px solid var(--line);
    border-radius: 0.6rem;
    padding: 0.7rem;
    background: var(--panel);
  }
  .event p {
    margin: 0.3rem 0 0;
  }
</style>
