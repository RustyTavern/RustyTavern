<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import LeaveDialog from './LeaveDialog.svelte';
  import DialogHost from './DialogHost.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { app } from '../lib/app.svelte';
  import { queue } from '../lib/chat/generation.svelte';
  import * as tabs from '../lib/tabs';
  import { tabKey } from '../lib/tabs';
  import { back, guardHistory, typing } from '../lib/ui/back.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import { search } from '../lib/chat/search.svelte';
  import type { TabTarget } from '../lib/api/types';
  import ChatList from './ChatList.svelte';
  import NavLinks from './NavLinks.svelte';
  import TabBar from './TabBar.svelte';
  import TabContent from './TabContent.svelte';
  import Toasts from './Toasts.svelte';
  import Lightbox from './ui/Lightbox.svelte';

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

  // On a phone, back from an open tab goes to the chat list first; only back
  // from the list leaves the app.
  $effect(() => {
    if (narrow && phoneView === 'tabs' && !app.soloTarget && app.tabSet.tabs.length) {
      return back.push({ close: () => (phoneView = 'chats'), esc: false });
    }
  });

  $effect(() => guardHistory(() => activeKey));

  $effect(() => {
    app.listShown = narrow && phoneView === 'chats' && !app.soloTarget;
  });

  // Seeing a chat reads it.
  $effect(() => {
    const a = app.active;
    if (a?.kind === 'chat' && unread.has(a.id) && app.lookingAt(a.id)) unread.clear(a.id);
  });

  const baseTitle = document.title;
  $effect(() => {
    document.title = unread.count ? `(${unread.count}) ${baseTitle}` : baseTitle;
  });

  function keydown(e: KeyboardEvent) {
    if (e.defaultPrevented || e.isComposing) return;
    if (e.key === 'Escape' && !e.ctrlKey && !e.altKey && !e.metaKey) {
      if (back.closeTop(true)) e.preventDefault();
      return;
    }
    // Alt+1 to Alt+9 switch tabs; Alt+9 is always the last one, as in browsers.
    if (e.altKey && !e.ctrlKey && !e.metaKey && /^Digit[1-9]$/.test(e.code) && !app.soloTarget) {
      const n = Number(e.code.slice(5));
      const count = app.tabSet.tabs.length;
      if (!count) return;
      e.preventDefault();
      app.focus(n === 9 ? count - 1 : Math.min(n, count) - 1);
      phoneView = 'tabs';
      return;
    }
    // Ctrl+W closes the front tab, Ctrl+Shift+W all of them, Ctrl+Tab and
    // Ctrl+Shift+Tab step through them. A browser keeps these keys for its own
    // tabs and never shows them to the page; the desktop window does.
    if (e.ctrlKey && !e.altKey && !e.metaKey && app.tabMode === 'in_app' && !app.soloTarget) {
      const k = e.key.toLowerCase();
      if (k === 'w') {
        e.preventDefault();
        if (e.shiftKey) void app.closeAll();
        else if (app.tabSet.active !== null) void app.close(app.tabSet.active);
        return;
      }
      if (e.key === 'Tab') {
        e.preventDefault();
        const to = tabs.neighbour(app.tabSet, e.shiftKey ? -1 : 1);
        if (to !== undefined) {
          app.focus(to);
          phoneView = 'tabs';
        }
        return;
      }
    }
    // "/" outside a text field jumps to the chat search.
    if (e.key === '/' && !e.ctrlKey && !e.altKey && !e.metaKey && !typing(e) && !back.top(true)) {
      const box = document.querySelector<HTMLInputElement>('input[aria-label="Search chats"], input[placeholder="Search chats"]');
      if (box && box.getClientRects().length) {
        e.preventDefault();
        box.focus();
      }
    }
  }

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

<svelte:window onkeydown={keydown} onbeforeunload={(e) => { if (app.guards.anyDirty()) e.preventDefault(); }} />

<div class={['shell', { narrow, solo: !!app.soloTarget }]}>
  {#if !app.soloTarget}
    <aside class={['side', { shown: !narrow || phoneView === 'chats' }]}>
      <ChatList onopen={openChat} />
      <NavLinks queued={queue.items.length} unsent={app.pendingOps} onpage={openPage} onsearch={() => ((phoneView = 'tabs'), search.open())} />
    </aside>
  {/if}

  <section class={['main', { shown: !narrow || phoneView === 'tabs' || !!app.soloTarget }]}>
    {#if !app.soloTarget && app.tabMode === 'in_app'}<TabBar />{/if}
    {#if app.safeMode?.active}
      <div class="safe" role="status">
        {app.safeMode.reason === 'failed_starts' ? t('shell.banner.safeModeFailedStarts') : t('shell.banner.safeMode')}
        <button class="link" onclick={() => app.open({ kind: 'settings' })}>{t('shell.banner.safeModeUndo')}</button>
      </div>
    {/if}
    {#if app.conn !== 'open' && app.phase === 'ready' && app.connSettled}
      <div class="conn" role="status">
        {app.conn === 'connecting' ? t('shell.banner.reconnecting') : t('shell.banner.paused')}
      </div>
    {/if}
    <div class="panes">
      <!-- Hidden tabs stay mounted: switching back costs nothing and loses nothing (UI-02). -->
      {#each panes as pane (tabKey(pane))}
        <div class={['pane', { hidden: tabKey(pane) !== activeKey }]}>
          <TabContent target={pane} active={tabKey(pane) === activeKey} />
        </div>
      {/each}
      {#if panes.length === 0}
        <div class="empty">
          <p>{t('shell.empty.title')}</p>
          <p class="muted">{narrow ? t('shell.empty.hintPhone') : t('shell.empty.hint')}</p>
        </div>
      {/if}
    </div>
  </section>

  {#if narrow && !app.soloTarget}
    <nav class="bottom">
      <button class={{ on: phoneView === 'chats' }} onclick={() => (phoneView = 'chats')}>
        {t('shell.phone.chats')}{#if unread.count}<span class="badge" aria-label={t('shell.phone.unread', { count: unread.count })}>{unread.count}</span>{/if}
      </button>
      <button class={{ on: phoneView === 'tabs' }} onclick={() => (phoneView = 'tabs')}>
        {app.tabSet.tabs.length ? t('shell.phone.openCount', { count: app.tabSet.tabs.length }) : t('shell.phone.open')}
      </button>
      <button onclick={() => openPage('library')}>{t('shell.phone.characters')}</button>
      <button onclick={() => openPage('settings')}>{t('shell.phone.settings')}</button>
    </nav>
  {/if}
  <Toasts />
  <Lightbox />
  <LeaveDialog />
  <DialogHost />
</div>

<style>
  .shell { height: 100%; display: grid; grid-template-columns: 300px 1fr; grid-template-rows: 1fr; }
  .shell.solo { grid-template-columns: 1fr; }
  .shell.narrow { grid-template-columns: 1fr; grid-template-rows: 1fr auto; }
  .side { display: flex; flex-direction: column; min-height: 0; background: var(--bg-2); border-right: 1px solid var(--border); }
  .main { display: flex; flex-direction: column; min-height: 0; min-width: 0; }
  .narrow .side, .narrow .main { grid-row: 1; grid-column: 1; }
  .narrow .side:not(.shown), .narrow .main:not(.shown) { display: none; }
  .panes { position: relative; flex: 1; min-height: 0; }
  .pane { position: absolute; inset: 0; display: flex; flex-direction: column; }
  .pane.hidden { display: none; }
  .empty { height: 100%; display: grid; place-content: center; text-align: center; }
  .empty p { margin: 4px; }
  .safe { font-size: 13px; padding: 4px 10px; background: #4a2323; color: var(--quote); }
  .safe .link { background: none; border: none; padding: 0; color: inherit; text-decoration: underline; cursor: pointer; font: inherit; }
  .conn { font-size: 13px; padding: 4px 10px; background: #3b2f1b; color: var(--quote); }
  .bottom { display: flex; border-top: 1px solid var(--border); background: var(--bg-2); padding-bottom: var(--safe-b); }
  .bottom button { flex: 1; border: 0; border-radius: 0; background: transparent; min-height: 48px; color: var(--muted); }
  .bottom button.on { color: var(--accent); }
  .badge { display: inline-block; min-width: 18px; padding: 0 5px; margin-left: 6px; border-radius: 999px; background: var(--accent); color: var(--bg); font-size: 11px; line-height: 18px; }
  :global(.kb-open) .bottom { display: none; }
</style>
