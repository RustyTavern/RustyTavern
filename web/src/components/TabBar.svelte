<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { app } from '../lib/app.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import { tabKey } from '../lib/tabs';
  import { menu as menuKeys, tabKeys } from '../lib/ui/arrowKeys';
  import type { TabTarget } from '../lib/api/types';
  import { knownChat } from '../lib/chat/chat.svelte';
  import { registry } from '../lib/ext/registry.svelte';
  import { PAGES, pageOfTab } from '../lib/settings/pages';
  import { library } from '../lib/library/library.svelte';

  import type { shell } from '../lib/i18n/en/shell';

  const PAGE_TITLES: Record<string, `shell.page.${keyof typeof shell.page}`> = {
    settings: 'shell.page.settings',
    trash: 'shell.page.trash',
    library: 'shell.page.library',
    tags: 'shell.page.tags',
    queue: 'shell.page.queue',
    link_library: 'shell.page.linkLibrary',
    inbox: 'shell.page.inbox',
    search: 'shell.page.search',
  };

  function title(tab: TabTarget): string {
    if (tab.kind === 'chat') return app.chatTitle(tab.id);
    if (tab.kind === 'character') return library.byId(tab.id)?.name ?? t('shell.page.character');
    if (tab.kind === 'extension') return registry.panel(tab.extension, tab.panel)?.title ?? tab.extension;
    if (tab.kind === 'creator') return tab.name;
    const page = pageOfTab(tab);
    if (page) return PAGES[page].title();
    const key = PAGE_TITLES[tab.kind];
    return key ? t(key) : tab.kind;
  }

  function busy(tab: TabTarget): boolean {
    if (tab.kind !== 'chat') return false;
    const c = knownChat(tab.id);
    return !!c && (c.typing.length > 0 || c.messages.some((m) => m.status === 'streaming' || m.status === 'queued'));
  }

  /** Only a dragged tab reorders. A file or text dropped on a tab does nothing. */
  function dropOn(to: number) {
    const from = app.dragTab;
    app.dragTab = null;
    if (from !== null) app.reorder(from, to);
  }

  /** The tab whose menu is open, and where. */
  let menu = $state<{ idx: number; x: number; y: number } | null>(null);
  const s = $derived(app.tabSet);
  const focusedIdx = $derived(s.side !== null && s.focused === 'side' ? s.side : s.active);

  /** The tab that has keyboard focus. Arrows move it without opening the tab. */
  let held = $state<string | null>(null);
  /** The one tab that Tab stops at. */
  const stop = $derived.by(() => {
    const at = s.tabs.findIndex((x) => tabKey(x) === held);
    return at >= 0 ? at : (focusedIdx ?? 0);
  });
  let bar = $state<HTMLElement>();
  const domId = (tab: TabTarget) => `tab-${encodeURIComponent(tabKey(tab))}`;
  const focusTab = (idx: number) => bar?.querySelectorAll<HTMLElement>('[role="tab"]')[idx]?.focus();

  /** Closes a tab and moves focus to the one that takes its place. */
  async function closeFrom(idx: number, fromKeyboard: boolean) {
    const count = s.tabs.length;
    await app.close(idx);
    if (s.tabs.length === count) return;
    // Later, because a chat that is shown now takes the cursor into its box.
    // Delete keeps it in the tab bar; the menu only makes sure it is not lost.
    setTimeout(() => {
      if (fromKeyboard || document.activeElement === document.body) focusTab(Math.min(idx, s.tabs.length - 1));
    });
  }

  function tabKeydown(e: KeyboardEvent, idx: number) {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      app.focus(idx);
    } else if (e.key === 'Delete') {
      e.preventDefault();
      void closeFrom(idx, true);
    }
  }

  function closeMenu() {
    const idx = menu?.idx;
    menu = null;
    if (idx !== undefined) focusTab(idx);
  }

  function openMenu(e: MouseEvent, idx: number) {
    e.preventDefault();
    menu = { idx, x: e.clientX, y: e.clientY };
  }

  function act(fn: (idx: number) => void) {
    const idx = menu?.idx;
    menu = null;
    if (idx !== undefined) fn(idx);
  }
</script>

<div class="bar" bind:this={bar} {@attach tabKeys({ show: false })}>
  <!-- A tab may not hold a button, and a tab list may hold only tabs, so the
       list names its tabs and the close buttons stand beside them. -->
  <div role="tablist" aria-owns={s.tabs.map(domId).join(' ')}></div>
  {#each app.tabSet.tabs as tab, i (tabKey(tab))}
    <div
      class={['tab', { on: s.active === i || (app.wide && s.side === i), beside: app.wide && s.side === i, focused: focusedIdx === i }]}
      role="presentation"
      draggable="true"
      ondragstart={() => (app.dragTab = i)}
      ondragend={() => (app.dragTab = null)}
      ondragover={(e) => app.dragTab !== null && e.preventDefault()}
      ondrop={() => dropOn(i)}
      oncontextmenu={(e) => openMenu(e, i)}
      onclick={() => app.focus(i)}
      onauxclick={(e) => e.button === 1 && app.close(i)}
    >
      <div
        class="name"
        role="tab"
        id={domId(tab)}
        tabindex={stop === i ? 0 : -1}
        aria-selected={focusedIdx === i}
        aria-keyshortcuts="Delete"
        title={app.wide && s.side === i ? t('shell.tabs.inSide') : undefined}
        onfocus={() => (held = tabKey(tab))}
        onblur={() => (held = null)}
        onkeydown={(e) => tabKeydown(e, i)}
      >
        {#if busy(tab)}<span class="dot" title={t('shell.tabs.writing')}></span>
        {:else if tab.kind === 'chat' && unread.has(tab.id)}<span class="dot new" title={t('shell.tabs.newReply')} aria-label={t('shell.tabs.newReply')}></span>{/if}
        <span class="t">{title(tab)}</span>
      </div>
      <button class="icon x" tabindex="-1" aria-describedby={domId(tab)} aria-label={t('shell.tabs.close')} onclick={(e) => (e.stopPropagation(), app.close(i))}>×</button>
    </div>
  {/each}
</div>

{#if menu}
  <div class="menu" role="menu" aria-label={t('shell.tabs.menu')} style:left={`${menu.x}px`} style:top={`${menu.y}px`} {@attach menuKeys(() => (menu = null))}>
    {#if app.wide && s.side !== menu.idx && s.tabs.length > 1}
      <button role="menuitem" onclick={() => act((idx) => app.dock(idx))}>{t('shell.tabs.openBeside')}</button>
    {/if}
    {#if app.wide && s.side !== null && (s.side === menu.idx || s.active === menu.idx)}
      <button role="menuitem" onclick={() => act(() => app.swap())}>{t('shell.tabs.swap')}</button>
    {/if}
    {#if app.wide && s.side === menu.idx}
      <button role="menuitem" onclick={() => act(() => app.undock())}>{t('shell.tabs.undock')}</button>
    {/if}
    <button role="menuitem" onclick={() => act((idx) => void closeFrom(idx, false))}>{t('shell.tabs.close')}</button>
  </div>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" aria-hidden="true" onclick={closeMenu} oncontextmenu={(e) => (e.preventDefault(), closeMenu())}></div>
{/if}

<style>
  .bar { display: flex; gap: 2px; overflow-x: auto; background: var(--bg-2); border-bottom: 1px solid var(--border); min-height: 40px; scrollbar-width: thin; }
  .tab {
    display: flex; align-items: center; gap: 6px; padding-right: 4px; max-width: 220px; min-width: 90px;
    border-right: 1px solid var(--border); cursor: pointer; color: var(--muted); user-select: none; flex: none;
  }
  .name { display: flex; align-items: center; gap: 6px; flex: 1; min-width: 0; align-self: stretch; padding-left: 12px; }
  .name:focus-visible { outline-offset: -2px; }
  .tab.on { background: var(--bg); color: var(--text); box-shadow: inset 0 -2px 0 var(--border); }
  .tab.focused { box-shadow: inset 0 -2px 0 var(--accent); }
  .tab.beside { border-left: 3px solid var(--accent); }
  .menu {
    position: fixed; z-index: 50; display: grid; min-width: 180px; padding: 4px;
    background: var(--bg-2); border: 1px solid var(--border); border-radius: var(--radius-sm); box-shadow: 0 6px 20px var(--shadow);
  }
  .menu button { text-align: left; background: none; border: 0; padding: 8px 10px; border-radius: var(--radius-xs); }
  .menu button:hover, .menu button:focus-visible { background: var(--bg); }
  .scrim { position: fixed; inset: 0; z-index: 49; }
  .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .x { font-size: var(--text-xl); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--ok); flex: none; animation: pulse 1.2s infinite; }
  .dot.new { background: var(--accent); animation: none; }
  @keyframes pulse { 50% { opacity: 0.3; } }
</style>
