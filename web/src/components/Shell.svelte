<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { tick } from 'svelte';
  import LeaveDialog from './LeaveDialog.svelte';
  import DialogHost from './DialogHost.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { app, WIDE_QUERY } from '../lib/app.svelte';
  import { queue } from '../lib/chat/generation.svelte';
  import * as tabs from '../lib/tabs';
  import { tabKey } from '../lib/tabs';
  import { back, guardHistory, typing } from '../lib/ui/back.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import { search } from '../lib/chat/search.svelte';
  import type { Pane, TabTarget } from '../lib/api/types';
  import ChatList from './ChatList.svelte';
  import Icon from './ui/Icon.svelte';
  import NavLinks from './NavLinks.svelte';
  import TabBar from './TabBar.svelte';
  import TabContent from './TabContent.svelte';
  import UnsentDialog from './chat/UnsentDialog.svelte';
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
    const mq = window.matchMedia(WIDE_QUERY);
    app.wide = mq.matches;
    const on = () => (app.wide = mq.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  });

  // One pane on narrow screens: a docked tab becomes a normal tab again.
  $effect(() => {
    if (!app.wide) app.undock();
  });

  $effect(() => {
    if (narrow && !app.active) phoneView = 'chats';
  });

  // On a phone, back from an open tab goes to the chat list first; only back
  // from the list leaves the app.
  $effect(() => {
    if (narrow && phoneView === 'tabs' && !app.soloTarget && app.tabSet.tabs.length) {
      return back.push({ close: () => (phoneView = 'chats'), esc: false, last: true });
    }
  });

  // A page opened over another view: back returns to that view.
  $effect(() => {
    const o = app.over;
    if (!o) return;
    if (app.wide || activeKey !== o.page) {
      app.over = null;
      return;
    }
    return back.push({ close: () => void app.closeOver(), esc: false });
  });

  $effect(() => guardHistory(() => mainKey + ' ' + sideKey));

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

  /** Switches tabs from the keyboard, taking the cursor along from a message box. */
  function switchTab(to: number) {
    const inBox = !!document.activeElement?.closest('.composer textarea');
    app.focus(to);
    phoneView = 'tabs';
    // A tab that was hidden focuses its own box. In split view the one switched
    // to may already be on screen, so nothing about it changes but the focus.
    if (inBox) void tick().then(() => panesEl?.querySelector<HTMLElement>('.pane.focused .composer textarea')?.focus());
  }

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
      switchTab(n === 9 ? count - 1 : Math.min(n, count) - 1);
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
        else {
          const f = tabs.focusedIndex(app.tabSet);
          if (f !== null) void app.close(f);
        }
        return;
      }
      if (e.key === 'Tab') {
        e.preventDefault();
        const to = tabs.neighbour(app.tabSet, e.shiftKey ? -1 : 1);
        if (to !== undefined) switchTab(to);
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

  const panes = $derived<TabTarget[]>(
    app.soloTarget
      ? app.soloSide && tabKey(app.soloSide) !== tabKey(app.soloTarget)
        ? [app.soloTarget, app.soloSide]
        : [app.soloTarget]
      : app.tabSet.tabs,
  );
  const activeKey = $derived(app.active ? tabKey(app.active) : '');
  const mainKey = $derived(app.shown.main ? tabKey(app.shown.main) : '');
  const sideKey = $derived(app.shown.side ? tabKey(app.shown.side) : '');
  const split = $derived(!!sideKey && sideKey !== mainKey);
  const canDrop = $derived(app.wide && app.dragTab !== null && !app.soloTarget && app.tabSet.tabs.length > 1);

  function whereOf(p: TabTarget): Pane | undefined {
    const key = tabKey(p);
    if (key === mainKey) return 'main';
    if (split && key === sideKey) return 'side';
    return undefined;
  }

  function focusOf(p: TabTarget) {
    const w = whereOf(p);
    if (w && split) app.focusPane(w);
  }

  let panesEl: HTMLDivElement | undefined = $state();
  let resizing = false;

  function clampWidth(px: number): number {
    const total = panesEl?.clientWidth ?? 1200;
    return Math.max(280, Math.min(px, total - 360));
  }

  function dividerDown(e: PointerEvent) {
    resizing = true;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
  }

  function dividerMove(e: PointerEvent) {
    if (!resizing || !panesEl) return;
    const r = panesEl.getBoundingClientRect();
    app.sideWidth = clampWidth(r.right - e.clientX - 3);
  }

  function dividerUp() {
    if (!resizing) return;
    resizing = false;
    app.setSideWidth(app.sideWidth);
  }

  function dividerKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 96 : 32;
    if (e.key === 'ArrowLeft') app.setSideWidth(clampWidth(app.sideWidth + step));
    else if (e.key === 'ArrowRight') app.setSideWidth(clampWidth(app.sideWidth - step));
    else return;
    e.preventDefault();
  }

  function dropBeside(e: DragEvent) {
    e.preventDefault();
    if (app.dragTab !== null) app.dock(app.dragTab);
    app.dragTab = null;
  }

  function openChat(id: number) {
    app.open({ kind: 'chat', id });
    phoneView = 'tabs';
  }

  function openPage(kind: 'settings' | 'trash' | 'endpoints' | 'library' | 'tags' | 'queue') {
    if (kind === 'settings') app.openSettings();
    else app.open({ kind });
    phoneView = 'tabs';
  }
</script>

<svelte:window onkeydown={keydown} onbeforeunload={(e) => { if (app.guards.anyDirty()) e.preventDefault(); }} />

<div class={['shell', { narrow, solo: !!app.soloTarget }]}>
  {#if !app.soloTarget}
    <aside class={['side', { shown: !narrow || phoneView === 'chats' }]}>
      <ChatList onopen={openChat} />
      <NavLinks queued={queue.items.length} unsent={app.pendingOps} onunsent={() => (app.unsentOpen = true)} onpage={openPage} onsearch={() => ((phoneView = 'tabs'), search.open())} />
    </aside>
  {/if}

  <section class={['main', { shown: !narrow || phoneView === 'tabs' || !!app.soloTarget }]}>
    {#if !app.soloTarget && app.tabMode === 'in_app'}<TabBar />{/if}
    {#if app.safeMode?.active}
      <div class="safe" role="status">
        {app.safeMode.reason === 'failed_starts' ? t('shell.banner.safeModeFailedStarts') : t('shell.banner.safeMode')}
        <button class="link" onclick={() => app.openSettingsPage('undo')}>{t('shell.banner.safeModeUndo')}</button>
      </div>
    {/if}
    {#if app.connBanner && app.phase === 'ready'}
      <div class="conn" role="status">
        {app.connDown === 'connecting' ? t('shell.banner.reconnecting') : t('shell.banner.paused')}
      </div>
    {/if}
    <div class={['panes', { split }]} bind:this={panesEl} style:--side-w={`${app.sideWidth}px`}>
      <!-- Hidden tabs stay mounted: switching back costs nothing and loses
           nothing (UI-02). Both panes draw from this one list, so moving a tab
           between panes never remounts it (ARCHITECTURE.md 13.1). -->
      {#each panes as pane (tabKey(pane))}
        <div
          class={['pane', whereOf(pane) ? `in-${whereOf(pane)}` : 'hidden', { focused: split && tabKey(pane) === activeKey }]}
          data-pane={whereOf(pane)}
          onpointerdowncapture={() => focusOf(pane)}
          onfocusincapture={() => focusOf(pane)}
        >
          <TabContent target={pane} active={whereOf(pane) !== undefined} />
        </div>
      {/each}
      {#if split}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <div
          class="divider"
          role="separator"
          aria-orientation="vertical"
          aria-label={t('shell.tabs.resize')}
          aria-valuenow={app.sideWidth}
          tabindex="0"
          onpointerdown={dividerDown}
          onpointermove={dividerMove}
          onpointerup={dividerUp}
          onpointercancel={dividerUp}
          onkeydown={dividerKey}
        ></div>
      {/if}
      {#if split && (app.soloTarget || app.tabMode !== 'in_app')}
        <!-- No tab bar here, so the side pane brings its own close button. -->
        <button class="icon side-close" aria-label={t('shell.tabs.closeSide')} title={t('shell.tabs.closeSide')} onclick={() => void app.closeSide()}>×</button>
      {/if}
      {#if canDrop}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div class="dropzone" role="region" aria-label={t('shell.tabs.dropBeside')} ondragover={(e) => e.preventDefault()} ondrop={dropBeside}>
          {t('shell.tabs.dropBeside')}
        </div>
      {/if}
      {#if panes.length === 0}
        <div class="empty">
          <p>{t('shell.empty.title')}</p>
          <p class="muted">{narrow ? t('shell.empty.hintPhone') : t('shell.empty.hint')}</p>
        </div>
      {/if}
    </div>
  </section>

  {#if narrow && !app.soloTarget}
    <nav class="bottom" aria-label={t('shell.nav.label')}>
      <button class={{ on: phoneView === 'chats' }} aria-label={t('shell.phone.chats')} title={t('shell.phone.chats')} onclick={() => (phoneView = 'chats')}>
        <Icon name="chats" size={22} />{#if unread.count}<span class="badge" aria-label={t('shell.phone.unread', { count: unread.count })}>{unread.count}</span>{/if}
      </button>
      <button class={{ on: phoneView === 'tabs' }} aria-label={app.tabSet.tabs.length ? t('shell.phone.openCount', { count: app.tabSet.tabs.length }) : t('shell.phone.open')} title={t('shell.phone.open')} onclick={() => (phoneView = 'tabs')}>
        <Icon name="tabs" size={22} />{#if app.tabSet.tabs.length}<span class="count" aria-hidden="true">{app.tabSet.tabs.length}</span>{/if}
      </button>
      <button aria-label={t('shell.phone.characters')} title={t('shell.phone.characters')} onclick={() => openPage('library')}><Icon name="characters" size={22} /></button>
      <button aria-label={t('shell.nav.tags')} title={t('shell.nav.tags')} onclick={() => openPage('tags')}><Icon name="tags" size={22} /></button>
      <button aria-label={t('shell.phone.settings')} title={t('shell.phone.settings')} onclick={() => openPage('settings')}><Icon name="settings" size={22} /></button>
    </nav>
  {/if}
  {#if app.unsentOpen}<UnsentDialog onclose={() => (app.unsentOpen = false)} />{/if}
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
  .panes.split { display: grid; grid-template-columns: minmax(0, 1fr) 6px minmax(0, var(--side-w)); }
  .split .pane { position: relative; inset: auto; grid-row: 1; min-width: 0; min-height: 0; }
  .split .pane.in-main { grid-column: 1; }
  .split .pane.in-side { grid-column: 3; }
  .split .pane.focused { box-shadow: inset 0 2px 0 var(--accent); }
  .divider { grid-row: 1; grid-column: 2; cursor: col-resize; background: var(--border); touch-action: none; }
  .divider:hover, .divider:focus-visible { background: var(--accent); }
  .side-close { position: absolute; top: 6px; right: 8px; z-index: 4; font-size: var(--text-2xl); }
  .dropzone {
    position: absolute; top: 0; right: 0; bottom: 0; width: 30%; z-index: 5; display: grid; place-content: center;
    border: 2px dashed var(--accent); background: color-mix(in srgb, var(--bg-2) 85%, transparent); color: var(--text);
  }
  .empty { height: 100%; display: grid; place-content: center; text-align: center; }
  .empty p { margin: 4px; }
  .safe { font-size: var(--text-md); padding: 4px 10px; background: var(--danger-bg); color: var(--text); }
  .safe .link { background: none; border: none; padding: 0; color: inherit; text-decoration: underline; cursor: pointer; font: inherit; }
  .conn { font-size: var(--text-md); padding: 4px 10px; background: var(--warn-bg); color: var(--text); }
  .bottom { display: flex; border-top: 1px solid var(--border); background: var(--bg-2); padding-bottom: var(--safe-b); }
  .bottom button { flex: 1; border: 0; border-radius: 0; background: transparent; min-height: 48px; color: var(--muted); }
  .bottom button { position: relative; display: grid; place-content: center; }
  .bottom button.on { color: var(--accent); }
  .bottom .badge { position: absolute; top: 4px; left: calc(50% + 6px); margin: 0; }
  .bottom .count { position: absolute; top: 4px; left: calc(50% + 8px); font-size: var(--text-xs); line-height: 14px; color: var(--muted); }
  .badge { display: inline-block; min-width: 18px; padding: 0 5px; margin-left: 6px; border-radius: var(--radius-pill); background: var(--accent); color: var(--bg); font-size: var(--text-xs); line-height: 18px; }
  :global(.kb-open) .bottom { display: none; }
</style>
