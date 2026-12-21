<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { app } from '../lib/app.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import { tabKey } from '../lib/tabs';
  import type { TabTarget } from '../lib/api/types';
  import { knownChat } from '../lib/chat/chat.svelte';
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
    generation: 'shell.page.generation',
    prompt_format: 'shell.page.promptFormat',
    personas: 'shell.page.personas',
    regex: 'shell.page.regex',
    presets: 'shell.page.presets',
    search: 'shell.page.search',
    cleanup: 'shell.page.cleanup',
    admin: 'shell.page.admin',
    devices: 'shell.page.devices',
  };

  function title(tab: TabTarget): string {
    if (tab.kind === 'chat') return app.chatTitle(tab.id);
    if (tab.kind === 'character') return library.byId(tab.id)?.name ?? t('shell.page.character');
    const key = PAGE_TITLES[tab.kind];
    return key ? t(key) : tab.kind;
  }

  function busy(tab: TabTarget): boolean {
    if (tab.kind !== 'chat') return false;
    const c = knownChat(tab.id);
    return !!c && (c.typing.length > 0 || c.messages.some((m) => m.status === 'streaming' || m.status === 'queued'));
  }

  let dragFrom = -1;
</script>

<div class="bar" role="tablist">
  {#each app.tabSet.tabs as tab, i (tabKey(tab))}
    <div
      class={['tab', { on: app.tabSet.active === i }]}
      role="tab"
      tabindex="0"
      aria-selected={app.tabSet.active === i}
      draggable="true"
      ondragstart={() => (dragFrom = i)}
      ondragover={(e) => e.preventDefault()}
      ondrop={() => app.reorder(dragFrom, i)}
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

<style>
  .bar { display: flex; gap: 2px; overflow-x: auto; background: var(--bg-2); border-bottom: 1px solid var(--border); min-height: 40px; scrollbar-width: thin; }
  .tab {
    display: flex; align-items: center; gap: 6px; padding: 0 4px 0 12px; max-width: 220px; min-width: 90px;
    border-right: 1px solid var(--border); cursor: pointer; color: var(--muted); user-select: none; flex: none;
  }
  .tab.on { background: var(--bg); color: var(--text); box-shadow: inset 0 -2px 0 var(--accent); }
  .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .x { font-size: 16px; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--ok); flex: none; animation: pulse 1.2s infinite; }
  .dot.new { background: var(--accent); animation: none; }
  @keyframes pulse { 50% { opacity: 0.3; } }
</style>
