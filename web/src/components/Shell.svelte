<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { queue } from '../lib/chat/generation.svelte';
  import { tabKey } from '../lib/tabs';
  import type { TabTarget } from '../lib/api/types';
  import ChatList from './ChatList.svelte';
  import TabBar from './TabBar.svelte';
  import TabContent from './TabContent.svelte';
  import Toasts from './Toasts.svelte';

  // Phones show one thing at a time; the bottom bar switches between them.
  let phoneView = $state<'chats' | 'tabs'>('tabs');
  let narrow = $state(false);

  $effect(() => {
    const mq = window.matchMedia('(max-width: 720px)');
    narrow = mq.matches;
    const on = () => (narrow = mq.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  });

  $effect(() => {
    if (narrow && !app.active) phoneView = 'chats';
  });

  const panes = $derived<TabTarget[]>(app.soloTarget ? [app.soloTarget] : app.tabSet.tabs);
  const activeKey = $derived(app.active ? tabKey(app.active) : '');

  function openChat(id: number) {
    app.open({ kind: 'chat', id });
    phoneView = 'tabs';
  }

  function openPage(kind: 'settings' | 'trash' | 'endpoints' | 'library' | 'queue') {
    app.open({ kind });
    phoneView = 'tabs';
  }
</script>

<div class={['shell', { narrow, solo: !!app.soloTarget }]}>
  {#if !app.soloTarget}
    <aside class={['side', { shown: !narrow || phoneView === 'chats' }]}>
      <ChatList onopen={openChat} />
      <div class="side-foot">
        <button class="icon" onclick={() => openPage('library')}>Characters</button>
        <button class="icon" onclick={() => openPage('settings')}>Settings</button>
        <button class="icon" onclick={() => openPage('trash')}>Trash</button>
        {#if queue.items.length}
          <button class="icon" onclick={() => openPage('queue')} title="Replies being written or waiting">Queue ({queue.items.length})</button>
        {/if}
        {#if app.pendingOps > 0}<span class="pending" title="Changes waiting to be sent">{app.pendingOps} unsent</span>{/if}
      </div>
    </aside>
  {/if}

  <section class={['main', { shown: !narrow || phoneView === 'tabs' || !!app.soloTarget }]}>
    {#if !app.soloTarget && app.tabMode === 'in_app'}<TabBar />{/if}
    {#if app.conn !== 'open' && app.phase === 'ready' && app.connSettled}
      <div class="conn" role="status">
        {app.conn === 'connecting' ? 'Reconnecting… changes are kept and sent when the server is back.' : 'Live updates paused.'}
      </div>
    {/if}
    <div class="panes">
      <!-- Hidden tabs stay mounted: switching back costs nothing and loses nothing (UI-02). -->
      {#each panes as t (tabKey(t))}
        <div class={['pane', { hidden: tabKey(t) !== activeKey }]}>
          <TabContent target={t} active={tabKey(t) === activeKey} />
        </div>
      {/each}
      {#if panes.length === 0}
        <div class="empty">
          <p>No chat open.</p>
          <p class="muted">Pick a chat from the list{narrow ? ' (Chats, below)' : ''}.</p>
        </div>
      {/if}
    </div>
  </section>

  {#if narrow && !app.soloTarget}
    <nav class="bottom">
      <button class={{ on: phoneView === 'chats' }} onclick={() => (phoneView = 'chats')}>Chats</button>
      <button class={{ on: phoneView === 'tabs' }} onclick={() => (phoneView = 'tabs')}>
        Open{app.tabSet.tabs.length ? ` (${app.tabSet.tabs.length})` : ''}
      </button>
      <button onclick={() => openPage('library')}>Characters</button>
      <button onclick={() => openPage('settings')}>Settings</button>
    </nav>
  {/if}
  <Toasts />
</div>

<style>
  .shell { height: 100%; display: grid; grid-template-columns: 300px 1fr; grid-template-rows: 1fr; }
  .shell.solo { grid-template-columns: 1fr; }
  .shell.narrow { grid-template-columns: 1fr; grid-template-rows: 1fr auto; }
  .side { display: flex; flex-direction: column; min-height: 0; background: var(--bg-2); border-right: 1px solid var(--border); }
  .side-foot { display: flex; gap: 4px; align-items: center; padding: 6px; border-top: 1px solid var(--border); }
  .pending { margin-left: auto; font-size: 12px; color: var(--quote); }
  .main { display: flex; flex-direction: column; min-height: 0; min-width: 0; }
  .narrow .side, .narrow .main { grid-row: 1; grid-column: 1; }
  .narrow .side:not(.shown), .narrow .main:not(.shown) { display: none; }
  .panes { position: relative; flex: 1; min-height: 0; }
  .pane { position: absolute; inset: 0; display: flex; flex-direction: column; }
  .pane.hidden { display: none; }
  .empty { height: 100%; display: grid; place-content: center; text-align: center; }
  .empty p { margin: 4px; }
  .conn { font-size: 13px; padding: 4px 10px; background: #3b2f1b; color: var(--quote); }
  .bottom { display: flex; border-top: 1px solid var(--border); background: var(--bg-2); padding-bottom: var(--safe-b); }
  .bottom button { flex: 1; border: 0; border-radius: 0; background: transparent; min-height: 48px; color: var(--muted); }
  .bottom button.on { color: var(--accent); }
  :global(.kb-open) .bottom { display: none; }
</style>
