<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every branch of a chat as a tree (CHAT-03). Only messages where the
     chat splits are listed, with the run of messages until the next split
     folded into one line, so a long chat with few branches stays short. -->
<script lang="ts">
  import { modal } from '../../lib/ui/modal.svelte';
  import { onMount } from 'svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import type { TreeNode } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();

  interface Row {
    node: TreeNode;
    depth: number;
    /** Messages folded after this one, until the next split or the end. */
    folded: number;
    last: TreeNode;
    onPath: boolean;
  }

  let rows = $state<Row[] | null>(null);
  let error = $state('');

  onMount(async () => {
    try {
      rows = layout(await chat.tree(), chat.head);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  });

  function layout(all: TreeNode[], head: number | null): Row[] {
    const live = all.filter((n) => !n.deleted);
    const kids = new Map<number | null, TreeNode[]>();
    for (const n of live) {
      const k = kids.get(n.parent_id) ?? [];
      k.push(n);
      kids.set(n.parent_id, k);
    }
    for (const k of kids.values()) k.sort((a, b) => a.id - b.id);
    const byId = new Map(live.map((n) => [n.id, n]));
    const path = new Set<number>();
    for (let at = head === null ? undefined : byId.get(head); at; at = at.parent_id === null ? undefined : byId.get(at.parent_id)) path.add(at.id);

    const out: Row[] = [];
    const walk = (start: TreeNode, depth: number) => {
      let last = start;
      let folded = 0;
      let next = kids.get(last.id) ?? [];
      while (next.length === 1) {
        last = next[0]!;
        folded++;
        next = kids.get(last.id) ?? [];
      }
      out.push({ node: start, depth, folded, last, onPath: path.has(start.id) });
      for (const c of next) walk(c, depth + 1);
    };
    for (const r of kids.get(null) ?? []) walk(r, 0);
    return out;
  }

  async function open(r: Row) {
    await chat.goTo(r.last.id);
    onclose();
  }
</script>


<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="bt-title">
  <div class="dialog">
    <header>
      <h2 id="bt-title">{t('chat.branches.title')}</h2>
      <button class="icon" onclick={onclose} aria-label={t('common.action.close')}>✕</button>
    </header>
    {#if error}
      <p class="error">{error}</p>
    {:else if !rows}
      <p class="muted">{t('common.state.loading')}</p>
    {:else if rows.length <= 1}
      <p class="muted">{t('chat.branches.one', { action: t('chat.message.branch') })}</p>
    {:else}
      <p class="muted small">{t('chat.branches.pick')}</p>
      <ul>
        {#each rows as r (r.node.id)}
          <li style:padding-left="{r.depth * 16}px">
            <button class={{ on: r.onPath }} onclick={() => open(r)}>
              <span class="who">{r.node.author_name}</span>
              <span class="text">{r.node.preview || '…'}</span>
              {#if r.folded}<span class="muted small">{t('chat.branches.folded', { count: r.folded })}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(640px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 8px; align-content: start; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
  .small { font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
  li button { width: 100%; display: flex; gap: 6px; align-items: baseline; text-align: left; background: none; border: 1px solid transparent; border-radius: var(--radius-sm); padding: 4px 6px; font-size: var(--text-md); }
  li button:hover { background: var(--bg-2); }
  li button.on { border-color: var(--accent); }
  .who { font-weight: 600; flex: none; }
  .text { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
