<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import NewGroup from './NewGroup.svelte';
  import Avatar from './ui/Avatar.svelte';
  import IconButton from './ui/IconButton.svelte';
  import { trashChat } from '../lib/chat/trashChat';

  let { onopen }: { onopen: (id: number) => void } = $props();
  let q = $state('');
  let newGroup = $state(false);
  // The command is shown as code, so the sentence is split around it.
  const none = $derived(t('shell.chats.none', { command: '\u0000' }).split('\u0000'));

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
  <input type="search" placeholder={t('shell.chats.search')} bind:value={q} aria-label={t('shell.chats.search')} />
  <button class="icon" title={t('shell.chats.newGroup')} aria-label={t('shell.chats.newGroup')} onclick={() => (newGroup = true)}>+</button>
</div>
{#if newGroup}
  <NewGroup onclose={() => (newGroup = false)} oncreated={(id) => ((newGroup = false), onopen(id))} />
{/if}
<ul class="list">
  {#each shown as c (c.id)}
    <li class="item">
      <div class="pic"><Avatar id={c.member_ids[0] ?? null} name={c.members[0] ?? c.title} size={40} /></div>
      <button class={['row', { unread: unread.has(c.id) }]} onclick={() => onopen(c.id)}>
        <span class="title">{#if unread.has(c.id)}<span class="new" aria-label={t('shell.chats.newReply')}></span>{/if}{c.title || c.members.join(', ') || t('shell.chats.untitled', { id: c.id })}</span>
        <span class="when muted">{when(c.updated_at)}</span>
        <span class="preview muted">{c.members.join(', ')}{c.last_preview ? `: ${c.last_preview}` : ''}</span>
      </button>
      <IconButton icon="trash" danger label={t('shell.chats.trash', { title: c.title || c.members.join(', ') })} onclick={() => trashChat(c.id, c.rev, c.title || c.members.join(', '))} />
    </li>
  {:else}
    <li class="none muted">
      {#if !app.chatsLoaded}{t('shell.chats.loading')}{:else if q}{t('shell.chats.noMatch', { query: q })}{:else if app.stEnabled}{none[0]}<code
          >rustytavern import-st</code
        >{none[1]}{:else}{t('shell.chats.noneCore')}{/if}
    </li>
  {/each}
</ul>

<style>
  .head { padding: 8px; border-bottom: 1px solid var(--border); display: flex; gap: 6px; }
  .head input { flex: 1; min-width: 0; }
  .list { list-style: none; margin: 0; padding: 0; overflow-y: auto; flex: 1; min-height: 0; }
  .item { display: flex; align-items: center; gap: 8px; padding-left: 10px; border-bottom: 1px solid var(--border); }
  .pic { flex: none; }
  .row {
    flex: 1; min-width: 0; text-align: left; display: grid; grid-template-columns: 1fr auto; gap: 2px 8px;
    border: 0; border-radius: 0; background: transparent; padding: 10px 12px;
  }
  .row:hover { background: var(--panel); }
  .title { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .when { font-size: var(--text-sm); }
  .new { display: inline-block; width: 8px; height: 8px; border-radius: 50%; background: var(--accent); margin-right: 6px; vertical-align: 1px; }
  .row.unread .preview { color: var(--text); }
  .preview { grid-column: 1 / -1; font-size: var(--text-md); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .none { padding: 16px; font-size: var(--text-lg); }
</style>
