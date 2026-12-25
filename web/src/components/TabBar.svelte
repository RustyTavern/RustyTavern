<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { app } from '../lib/app.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import { tabKey } from '../lib/tabs';
  import { closable } from '../lib/ui/back.svelte';
  import type { TabTarget } from '../lib/api/types';
  import { knownChat } from '../lib/chat/chat.svelte';
  import { registry } from '../lib/ext/registry.svelte';
  import { library } from '../lib/library/library.svelte';

  import type { shell } from '../lib/i18n/en/shell';

  const PAGE_TITLES: Record<string, `shell.page.${keyof typeof shell.page}`> = {
    settings: 'shell.page.settings',
    trash: 'shell.page.trash',
    endpoints: 'shell.page.endpoints',
    connections: 'shell.page.connections',
    library: 'shell.page.library',
    tags: 'shell.page.tags',
    queue: 'shell.page.queue',
    link_library: 'shell.page.linkLibrary',
    inbox: 'shell.page.inbox',
    world_info: 'shell.page.worldInfo',
    memory: 'shell.page.memory',
    summaries: 'shell.page.summaries',
    generation: 'shell.page.generation',
    tools: 'shell.page.tools',
    prompt_format: 'shell.page.promptFormat',
    personas: 'shell.page.personas',
    regex: 'shell.page.regex',
    presets: 'shell.page.presets',
    search: 'shell.page.search',
    cleanup: 'shell.page.cleanup',
    admin: 'shell.page.admin',
    devices: 'shell.page.devices',
    copy: 'shell.page.copy',
    appearance: 'shell.page.appearance',
    extensions: 'shell.page.extensions',
  };

  function title(tab: TabTarget): string {
    if (tab.kind === 'chat') return app.chatTitle(tab.id);
    if (tab.kind === 'character') return library.byId(tab.id)?.name ?? t('shell.page.character');
    if (tab.kind === 'extension') return registry.panel(tab.extension, tab.panel)?.title ?? tab.extension;
    if (tab.kind === 'creator') return tab.name;
    const key = PAGE_TITLES[tab.kind];
    return key ? t(key) : tab.kind;
  }

  function busy(tab: TabTarget): boolean {
    if (tab.kind !== 'chat') return false;
    const c = knownChat(tab.id);
    return !!c && (c.typing.length > 0 || c.messages.some((m) => m.status === 'streaming' || m.status === 'queued'));
  }

  let dragFrom = -1;

  /** The tab whose menu is open, and where. */
  let menu = $state<{ idx: number; x: number; y: number } | null>(null);
  const s = $derived(app.tabSet);
  const focusedIdx = $derived(s.side !== null && s.focused === 'side' ? s.side : s.active);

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

<div class="bar" role="tablist">
  {#each app.tabSet.tabs as tab, i (tabKey(tab))}
    <div
      class={['tab', { on: s.active === i || (app.wide && s.side === i), beside: app.wide && s.side === i, focused: focusedIdx === i }]}
      role="tab"
      tabindex="0"
      aria-selected={focusedIdx === i}
      title={app.wide && s.side === i ? t('shell.tabs.inSide') : undefined}
      draggable="true"
      ondragstart={() => ((dragFrom = i), (app.dragTab = i))}
      ondragend={() => (app.dragTab = null)}
      ondragover={(e) => e.preventDefault()}
      ondrop={() => ((app.dragTab = null), app.reorder(dragFrom, i))}
      oncontextmenu={(e) => openMenu(e, i)}
      onclick={() => app.focus(i)}
      onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && app.focus(i)}
      onauxclick={(e) => e.button === 1 && app.close(i)}
    >
      {#if busy(tab)}<span class="dot" title={t('shell.tabs.writing')}></span>
      {:else if tab.kind === 'chat' && unread.has(tab.id)}<span class="dot new" title={t('shell.tabs.newReply')} aria-label={t('shell.tabs.newReply')}></span>{/if}
      <span class="t">{title(tab)}</span>
      <button class="icon x" aria-label={t('shell.tabs.close')} onclick={(e) => (e.stopPropagation(), app.close(i))}>×</button>
    </div>
  {/each}
</div>

{#if menu}
  <div class="menu" role="menu" aria-label={t('shell.tabs.menu')} style:left={`${menu.x}px`} style:top={`${menu.y}px`} {@attach closable(() => (menu = null))}>
    {#if app.wide && s.side !== menu.idx && s.tabs.length > 1}
      <button role="menuitem" onclick={() => act((idx) => app.dock(idx))}>{t('shell.tabs.openBeside')}</button>
    {/if}
    {#if app.wide && s.side !== null && (s.side === menu.idx || s.active === menu.idx)}
      <button role="menuitem" onclick={() => act(() => app.swap())}>{t('shell.tabs.swap')}</button>
    {/if}
    {#if app.wide && s.side === menu.idx}
      <button role="menuitem" onclick={() => act(() => app.undock())}>{t('shell.tabs.undock')}</button>
    {/if}
    <button role="menuitem" onclick={() => act((idx) => void app.close(idx))}>{t('shell.tabs.close')}</button>
  </div>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" aria-hidden="true" onclick={() => (menu = null)} oncontextmenu={(e) => (e.preventDefault(), (menu = null))}></div>
{/if}

<style>
  .bar { display: flex; gap: 2px; overflow-x: auto; background: var(--bg-2); border-bottom: 1px solid var(--border); min-height: 40px; scrollbar-width: thin; }
  .tab {
    display: flex; align-items: center; gap: 6px; padding: 0 4px 0 12px; max-width: 220px; min-width: 90px;
    border-right: 1px solid var(--border); cursor: pointer; color: var(--muted); user-select: none; flex: none;
  }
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
