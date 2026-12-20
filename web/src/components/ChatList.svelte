<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import NewGroup from './NewGroup.svelte';

  let { onopen }: { onopen: (id: number) => void } = $props();
  let q = $state('');
  let newGroup = $state(false);

  const shown = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    if (!needle) return app.chats;
    return app.chats.filter(
      (c) => c.title.toLowerCase().includes(needle) || c.members.some((m) => m.toLowerCase().includes(needle)),
    );
  });

  function when(secs: number): string {
    const d = new Date(secs * 1000);
    const today = new Date();
    return d.toDateString() === today.toDateString()
      ? d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
      : d.toLocaleDateString();
  }
</script>

<div class="head">
  <input type="search" placeholder="Search chats" bind:value={q} aria-label="Search chats" />
  <button class="icon" title="New group chat" aria-label="New group chat" onclick={() => (newGroup = true)}>+</button>
</div>
{#if newGroup}
  <NewGroup onclose={() => (newGroup = false)} oncreated={(id) => ((newGroup = false), onopen(id))} />
{/if}
<ul class="list">
  {#each shown as c (c.id)}
    <li>
      <button class={['row', { unread: unread.has(c.id) }]} onclick={() => onopen(c.id)}>
        <span class="title">{#if unread.has(c.id)}<span class="new" aria-label="New reply"></span>{/if}{c.title || c.members.join(', ') || `Chat ${c.id}`}</span>
        <span class="when muted">{when(c.updated_at)}</span>
        <span class="preview muted">{c.members.join(', ')}{c.last_preview ? `: ${c.last_preview}` : ''}</span>
      </button>
    </li>
  {:else}
    <li class="none muted">
      {#if !app.chatsLoaded}Loading chats…{:else if q}No chat matches “{q}”.{:else}No chats yet. Import from SillyTavern with
        <code>rustytavern import-st</code>, or start one from a character.{/if}
    </li>
  {/each}
</ul>

<style>
  .head { padding: 8px; border-bottom: 1px solid var(--border); display: flex; gap: 6px; }
  .head input { flex: 1; min-width: 0; }
  .list { list-style: none; margin: 0; padding: 0; overflow-y: auto; flex: 1; min-height: 0; }
  .row {
    width: 100%; text-align: left; display: grid; grid-template-columns: 1fr auto; gap: 2px 8px;
    border: 0; border-radius: 0; border-bottom: 1px solid var(--border); background: transparent; padding: 10px 12px;
  }
  .row:hover { background: var(--panel); }
  .title { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .when { font-size: 12px; }
  .new { display: inline-block; width: 8px; height: 8px; border-radius: 50%; background: var(--accent); margin-right: 6px; vertical-align: 1px; }
  .row.unread .preview { color: var(--text); }
  .preview { grid-column: 1 / -1; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .none { padding: 16px; font-size: 14px; }
</style>
