<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { unread } from '../lib/chat/unread.svelte';
  import { tabKey } from '../lib/tabs';
  import type { TabTarget } from '../lib/api/types';
  import { knownChat } from '../lib/chat/chat.svelte';
  import { library } from '../lib/library/library.svelte';

  const PAGE_TITLES: Record<string, string> = {
    settings: 'Settings',
    trash: 'Trash',
    endpoints: 'Approved addresses',
    connections: 'Connections',
    library: 'Characters',
    tags: 'Tags',
    queue: 'Replies queue',
    link_library: 'Link your library',
    inbox: 'Inbox',
    world_info: 'World Info',
    generation: 'Generation',
    prompt_format: 'Prompt format',
    personas: 'Personas',
    search: 'Search',
    cleanup: 'Clean up',
    admin: 'Admin',
    devices: 'Paired devices',
  };

  function title(t: TabTarget): string {
    if (t.kind === 'chat') return app.chatTitle(t.id);
    if (t.kind === 'character') return library.byId(t.id)?.name ?? 'Character';
    return PAGE_TITLES[t.kind] ?? t.kind;
  }

  function busy(t: TabTarget): boolean {
    if (t.kind !== 'chat') return false;
    const c = knownChat(t.id);
    return !!c && (c.typing.length > 0 || c.messages.some((m) => m.status === 'streaming' || m.status === 'queued'));
  }

  let dragFrom = -1;
</script>

<div class="bar" role="tablist">
  {#each app.tabSet.tabs as t, i (tabKey(t))}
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
      {#if busy(t)}<span class="dot" title="Writing"></span>
      {:else if t.kind === 'chat' && unread.has(t.id)}<span class="dot new" title="New reply" aria-label="New reply"></span>{/if}
      <span class="t">{title(t)}</span>
      <button class="icon x" aria-label="Close tab" onclick={(e) => (e.stopPropagation(), app.close(i))}>×</button>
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
