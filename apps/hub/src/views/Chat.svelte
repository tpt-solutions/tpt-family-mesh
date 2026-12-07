<script lang="ts">
  // SPDX-License-Identifier: MIT OR Apache-2.0
  import { mesh, type Snapshot } from '../lib/mesh';

  let { view }: { view: Snapshot } = $props();
  let text = $state('');

  // Messages count as read while this view is open.
  $effect(() => {
    mesh.setChatVisible(true);
    return () => mesh.setChatVisible(false);
  });

  const stateLabel: Record<string, string> = {
    sent: 'Sent',
    delivered: 'Delivered',
    read: 'Read',
  };

  function send(e: SubmitEvent): void {
    e.preventDefault();
    mesh.sendChat(text);
    text = '';
  }
</script>

<section aria-labelledby="chat-heading" class="app">
  <h2 id="chat-heading">Chat</h2>
  <ol class="log" aria-live="polite" aria-label="Chat messages" data-testid="chat-log">
    {#each view.chat as line (line.id)}
      <li class="msg" class:mine={line.mine} data-testid="chat-line">
        <span class="from">{line.from}</span>
        <span class="text">{line.text}</span>
        {#if line.mine && line.state}
          <span class="state" data-testid="chat-state">{stateLabel[line.state]}</span>
        {/if}
      </li>
    {:else}
      <li class="muted">
        No messages yet. Messages you send reach every connected device, and devices that were away
        catch up when they reconnect.
      </li>
    {/each}
  </ol>
  <form onsubmit={send} class="composer">
    <label class="sr-only" for="chat-input">Message</label>
    <input
      id="chat-input"
      data-testid="chat-input"
      bind:value={text}
      autocomplete="off"
      placeholder="Write a message"
    />
    <button type="submit" data-testid="chat-send">Send</button>
  </form>
</section>

<style>
  .log {
    list-style: none;
    padding: 0;
    margin: 0 0 1rem;
    display: grid;
    gap: 0.4rem;
    max-height: 60vh;
    overflow-y: auto;
  }
  .msg {
    display: grid;
    gap: 0.15rem;
    padding: 0.5rem 0.7rem;
    border-radius: 0.6rem;
    background: var(--panel);
    border: 1px solid var(--line);
    max-width: min(100%, 36rem);
  }
  .msg.mine {
    justify-self: end;
    background: var(--mine);
  }
  .from {
    font-size: 0.8rem;
    color: var(--muted);
  }
  .state {
    font-size: 0.75rem;
    color: var(--muted);
    justify-self: end;
  }
  .composer {
    display: flex;
    gap: 0.5rem;
  }
  .composer input {
    flex: 1;
    min-width: 0;
  }
</style>
