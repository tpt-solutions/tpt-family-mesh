<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { mesh, type Snapshot } from '../lib/mesh';

  let { view }: { view: Snapshot } = $props();
  let newList = $state('');
  let drafts = $state<Record<string, string>>({});
  let focused = $state<string | undefined>(undefined);

  // This device announces the list it is editing. Other devices show it as a hint.
  $effect(() => {
    mesh.setEditing(focused);
    return () => mesh.setEditing(undefined);
  });

  function editorsFor(listId: string): string[] {
    return view.editors.filter((e) => e.listId === listId).map((e) => e.label);
  }

  function addItem(e: SubmitEvent, listId: string): void {
    e.preventDefault();
    mesh.addItem(listId, drafts[listId] ?? '');
    drafts[listId] = '';
  }

  function createList(e: SubmitEvent): void {
    e.preventDefault();
    mesh.createList(newList);
    newList = '';
  }
</script>

<section aria-labelledby="lists-heading" class="app">
  <h2 id="lists-heading">Lists</h2>
  <form onsubmit={createList} class="row">
    <label class="sr-only" for="new-list">New list name</label>
    <input
      id="new-list"
      data-testid="new-list-name"
      bind:value={newList}
      placeholder="New list, such as Groceries"
      autocomplete="off"
    />
    <button type="submit">Create list</button>
  </form>

  <div class="lists">
    {#each view.lists as list (list.id)}
      <article class="card" aria-labelledby={`list-${list.id}`} data-testid="list-card">
        <h3 id={`list-${list.id}`}>{list.name}</h3>
        {#if editorsFor(list.id).length > 0}
          <p class="hint" data-testid="list-editors">
            {editorsFor(list.id).join(', ')}
            {editorsFor(list.id).length > 1 ? 'are' : 'is'} editing this list
          </p>
        {/if}
        <ul
          class="plain"
          onfocusin={() => (focused = list.id)}
          onfocusout={() => (focused = undefined)}
        >
          {#each list.items as item (item.id)}
            <li class="item">
              <label>
                <input
                  type="checkbox"
                  checked={item.done}
                  onchange={() => mesh.toggleItem(item.id)}
                />
                <span class:done={item.done}>{item.text}</span>
              </label>
              <button
                type="button"
                class="link"
                onclick={() => mesh.removeItem(item.id)}
                aria-label={`Remove ${item.text}`}>Remove</button
              >
            </li>
          {:else}
            <li class="muted">No items yet.</li>
          {/each}
        </ul>
        <form
          onsubmit={(e) => addItem(e, list.id)}
          class="row"
          onfocusin={() => (focused = list.id)}
          onfocusout={() => (focused = undefined)}
        >
          <label class="sr-only" for={`draft-${list.id}`}>New item for {list.name}</label>
          <input
            id={`draft-${list.id}`}
            bind:value={drafts[list.id]}
            placeholder="Add an item"
            autocomplete="off"
          />
          <button type="submit">Add</button>
        </form>
        <button type="button" class="link danger" onclick={() => mesh.removeList(list.id)}
          >Delete list</button
        >
      </article>
    {:else}
      <p class="muted">No lists yet. Lists you create sync to every connected device.</p>
    {/each}
  </div>
</section>

<style>
  .row {
    display: flex;
    gap: 0.5rem;
    margin: 0.5rem 0;
  }
  .row input {
    flex: 1;
    min-width: 0;
  }
  .lists {
    display: grid;
    gap: 1rem;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 280px), 1fr));
    margin-top: 1rem;
  }
  .card {
    border: 1px solid var(--line);
    border-radius: 0.6rem;
    padding: 0.8rem;
    background: var(--panel);
  }
  .card h3 {
    margin: 0 0 0.4rem;
    font-size: 1.05rem;
  }
  .item {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    padding: 0.2rem 0;
  }
  .item label {
    display: flex;
    gap: 0.4rem;
    align-items: center;
  }
  .done {
    text-decoration: line-through;
    color: var(--muted);
  }
  .hint {
    font-size: 0.85rem;
    color: var(--accent);
  }
</style>
