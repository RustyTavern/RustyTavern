<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The chat list. Every chat is in memory and only the rows near the screen
     are drawn, so hundreds of chats stay quick (CHAT-11). -->
<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import { app } from '../lib/app.svelte';
  import { chatName, type ChatRow, type GroupBy, groupRows, searchChats } from '../lib/chat/chatList';
  import { trashChat } from '../lib/chat/trashChat';
  import { unread } from '../lib/chat/unread.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { closable } from '../lib/ui/back.svelte';
  import ChatBulkBar from './ChatBulkBar.svelte';
  import ChatShelves from './ChatShelves.svelte';
  import NewChat from './NewChat.svelte';
  import NewGroup from './NewGroup.svelte';
  import Avatar from './ui/Avatar.svelte';
  import Icon from './ui/Icon.svelte';
  import IconButton from './ui/IconButton.svelte';
  import Select from './ui/Select.svelte';
  import VirtualList from './ui/VirtualList.svelte';

  let { onopen }: { onopen: (id: number) => void } = $props();

  const GROUPS = [
    { value: 'none', label: 'shell.chats.group.none' },
    { value: 'character', label: 'shell.chats.group.character' },
    { value: 'folder', label: 'shell.chats.group.folder' },
  ] as const satisfies readonly { value: GroupBy; label: string }[];
  // How this device looks at the list; where chats are kept is on the server.
  const VIEW = 'rt.chats.view';
  function savedView(): { by: GroupBy; closed: string[] } {
    try {
      const v = JSON.parse(localStorage.getItem(VIEW) ?? '{}') as { by?: GroupBy; closed?: unknown };
      return {
        by: GROUPS.find((g) => g.value === v.by)?.value ?? 'none',
        closed: Array.isArray(v.closed) ? v.closed.filter((k): k is string => typeof k === 'string') : [],
      };
    } catch {
      return { by: 'none', closed: [] };
    }
  }
  const view = savedView();
  let by = $state<GroupBy>(view.by);
  const closed = new SvelteSet<string>(view.closed);
  $effect(() => localStorage.setItem(VIEW, JSON.stringify({ by, closed: [...closed] })));

  let q = $state('');
  let newGroup = $state(false);
  let newChat = $state(false);
  let plus = $state(false);
  let plusButton = $state<HTMLButtonElement>();
  // The menu item is gone once it is chosen; the dialog gives focus back to the + button.
  function choose(open: () => void) {
    plus = false;
    plusButton?.focus();
    open();
  }
  let shelves = $state(false);
  let collectionId = $state<number | null>(null);
  // It can be deleted, here or elsewhere, while it is shown.
  const collection = $derived(app.chatCollections.find((c) => c.id === collectionId));

  // The command is shown as code, so the sentence is split around it.
  const none = $derived(t('shell.chats.none', { command: '\u0000' }).split('\u0000'));

  const shown = $derived.by(() => {
    const id = collection?.id;
    return searchChats(id === undefined ? app.chats : app.chats.filter((c) => c.collection_ids.includes(id)), q);
  });
  const rows = $derived(
    groupRows(shown, {
      by,
      folders: app.chatFolders,
      // A search result must not hide in a closed group.
      closed: q.trim() ? new Set() : closed,
      emptyFolders: !q.trim() && !collection,
      labels: { groupChats: t('shell.chats.group.groupChats'), noCharacter: t('shell.chats.group.noCharacter'), noFolder: t('shell.organize.noFolder') },
    }),
  );

  let selecting = $state(false);
  const picked = new SvelteSet<number>();
  // Only chats on show count, so nothing happens to one the user cannot see.
  const pickedChats = $derived(shown.filter((c) => picked.has(c.id)));
  const allPicked = $derived(shown.length > 0 && pickedChats.length === shown.length);

  function toggle<T>(set: SvelteSet<T>, k: T) {
    if (!set.delete(k)) set.add(k);
  }

  function stopSelecting() {
    selecting = false;
    picked.clear();
  }

  function pickAll() {
    const all = allPicked;
    picked.clear();
    if (!all) for (const c of shown) picked.add(c.id);
  }

  const name = (c: ChatRow) => chatName(c) || t('shell.chats.untitled', { id: c.id });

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
  <div class="plus">
    <button class="icon" bind:this={plusButton} title={t('shell.chats.new')} aria-label={t('shell.chats.new')} aria-haspopup="menu" aria-expanded={plus} onclick={() => (plus = !plus)}>+</button>
    {#if plus}
      <div class="menu" role="menu" {@attach closable(() => (plus = false))}>
        <button role="menuitem" onclick={() => choose(() => (newChat = true))}>{t('shell.chats.newChat')}</button>
        <button role="menuitem" onclick={() => choose(() => (newGroup = true))}>{t('shell.chats.newGroup')}</button>
      </div>
    {/if}
  </div>
</div>
<div class="head views">
  <Select value={by} label={t('shell.chats.groupBy')} options={GROUPS.map((g) => ({ value: g.value, label: t(g.label) }))} onchange={(v) => (by = v as GroupBy)} />
  {#if app.chatCollections.length}
    <Select
      value={collection ? String(collection.id) : ''}
      label={t('shell.chats.show')}
      options={[{ value: '', label: t('shell.chats.all') }, ...app.chatCollections.map((c) => ({ value: String(c.id), label: c.name }))]}
      onchange={(v) => (collectionId = v ? Number(v) : null)}
    />
  {/if}
  <IconButton icon="folder" label={t('shell.organize.title')} onclick={() => (shelves = true)} />
  <IconButton icon="select" label={t('shell.chats.select')} pressed={selecting} onclick={() => (selecting ? stopSelecting() : (selecting = true))} />
</div>
{#if selecting}
  <ChatBulkBar chats={pickedChats} {collection} all={allPicked} onall={pickAll} ondone={stopSelecting} />
{/if}
{#if newChat}
  <NewChat onclose={() => (newChat = false)} oncreated={(id) => ((newChat = false), onopen(id))} />
{/if}
{#if newGroup}
  <NewGroup onclose={() => (newGroup = false)} oncreated={(id) => ((newGroup = false), onopen(id))} />
{/if}
{#if shelves}
  <ChatShelves onclose={() => (shelves = false)} />
{/if}

<div class="list" role="list">
  {#if rows.length}
    <VirtualList items={rows} key={(r) => r.key} estimate={61} overscan={600} bottom={false}>
      {#snippet row(r)}
        {#if r.kind === 'group'}
          <div role="listitem">
            <button class="group" aria-expanded={r.open} onclick={() => toggle(closed, r.key)}>
              <span class={['chev', { open: r.open }]}><Icon name="chevron" size={14} /></span>
              <span class="label">{r.label}</span>
              <span class="muted">{r.count}</span>
            </button>
          </div>
        {:else}
          {const c = $derived(r.chat)}
          <div class="item" role="listitem">
            {#if selecting}
              <input type="checkbox" checked={picked.has(c.id)} aria-label={t('shell.chats.pick', { title: name(c) })} onchange={() => toggle(picked, c.id)} />
            {/if}
            <div class="pic"><Avatar id={c.member_ids[0] ?? null} name={c.members[0] ?? c.title} size={40} /></div>
            <button class={['row', { unread: unread.has(c.id) }]} onclick={() => (selecting ? toggle(picked, c.id) : onopen(c.id))}>
              <span class="title">{#if unread.has(c.id)}<span class="new" aria-label={t('shell.chats.newReply')}></span>{/if}{name(c)}</span>
              <span class="when muted">{when(c.updated_at)}</span>
              <span class="preview muted">{c.members.join(', ')}{c.last_preview ? `: ${c.last_preview}` : ''}</span>
            </button>
            {#if !selecting}
              <IconButton icon="trash" danger label={t('shell.chats.trash', { title: chatName(c) })} onclick={() => trashChat(c.id, c.rev, chatName(c))} />
            {/if}
          </div>
        {/if}
      {/snippet}
    </VirtualList>
  {:else}
    <div class="none muted" role="listitem">
      {#if !app.chatsLoaded}{t('shell.chats.loading')}{:else if q}{t('shell.chats.noMatch', { query: q })}{:else if collection}{t('shell.chats.emptyCollection', { name: collection.name })}{:else if app.stEnabled}{none[0]}<code
          >rustytavern import-st</code
        >{none[1]}{:else}{t('shell.chats.noneCore')}{/if}
      {#if app.chatsLoaded && !q && !collection}
        <div class="actions">
          <button class="primary" onclick={() => (newChat = true)}>{t('shell.chats.newChat')}</button>
          <button onclick={() => (newGroup = true)}>{t('shell.chats.newGroup')}</button>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .head { padding: 8px; border-bottom: 1px solid var(--border); display: flex; gap: 6px; }
  .head input { flex: 1; min-width: 0; }
  .plus { position: relative; }
  .menu { position: absolute; right: 0; top: 100%; z-index: 10; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 4px; display: grid; min-width: 150px; }
  .menu button { text-align: left; color: inherit; font-size: var(--text-md); background: none; border: none; padding: 8px; border-radius: var(--radius-xs); white-space: nowrap; }
  .menu button:hover { background: var(--bg-2); }
  .actions { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 12px; }
  .views { padding: 4px 8px; align-items: center; }
  .views :global(.select) { flex: 1; min-width: 0; font-size: var(--text-md); }
  .list { flex: 1; min-height: 0; }
  .item { display: flex; align-items: center; gap: 8px; padding-left: 10px; border-bottom: 1px solid var(--border); }
  .pic { flex: none; }
  .group { display: flex; align-items: center; gap: 6px; width: 100%; min-height: 36px; padding: 4px 12px 4px 10px; border: 0; border-bottom: 1px solid var(--border); border-radius: 0; background: var(--panel); text-align: left; font-size: var(--text-md); }
  .label { flex: 1; min-width: 0; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chev { flex: none; }
  .chev.open { transform: rotate(90deg); }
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
