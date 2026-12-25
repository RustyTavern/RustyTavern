<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One memory in a book (MEM-01): what it is and covers, its switches, and
     its text and versions once opened. -->
<script lang="ts">
  import Icon from '../ui/Icon.svelte';
  import IconButton from '../ui/IconButton.svelte';
  import Select from '../ui/Select.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Memory, MemoryMode } from '../../lib/api/types';
  import { search } from '../../lib/chat/search.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { covered, nameOf, type Messages } from '../../lib/memory/memory';
  import { attempt, trash, updateMemory } from '../../lib/memory/ops';
  import MemoryText from './MemoryText.svelte';
  import MemoryVersions from './MemoryVersions.svelte';

  interface Props {
    memory: Memory;
    /** The chat this is shown in, or null outside of one. */
    chat: number | null;
    messages: Messages | null;
    /** The books it can be in, its own included. */
    books: { id: number; name: string }[];
    first: boolean;
    last: boolean;
    onmove: (by: -1 | 1) => void;
    onreload: () => Promise<void>;
    /** Called before the page goes to the covered messages. */
    onleave?: () => void;
  }
  let { memory, chat, messages, books, first, last, onmove, onreload, onleave }: Props = $props();

  let open = $state(false);
  let showVersions = $state(false);
  let dirty = $state(false);
  let busy = $state(false);

  const name = $derived(nameOf(memory) || t('memory.untitled'));
  const range = $derived(covered(memory, chat, messages));
  const tier = $derived(memory.tier === 1 ? t('memory.tier.scene') : memory.tier === 2 ? t('memory.tier.arc') : t('memory.tier.higher', { tier: memory.tier }));

  async function change(patch: Parameters<typeof updateMemory>[1]) {
    busy = true;
    await attempt(() => updateMemory(memory, patch));
    // Also after a refusal, so the switches show what is stored.
    await onreload();
    busy = false;
  }

  function go() {
    if (range?.kind === 'here') search.jump(chat!, range.first);
    else if (range?.kind === 'other') search.jump(range.chat, range.first);
    onleave?.();
  }
</script>

<li class={{ off: !memory.enabled }} data-memory={memory.id}>
  <div class="line">
    <input type="checkbox" aria-label={t('memory.on', { name })} bind:checked={() => memory.enabled, (on) => void change({ enabled: on })} disabled={busy} />
    <button class="name" aria-expanded={open} onclick={() => (open = !open)}><span class={['turn', { open }]}><Icon name="chevron" size={14} /></span><span class="words">{name}</span></button>
    <IconButton icon="up" label={t('memory.up', { name })} disabled={busy || first} onclick={() => onmove(-1)} />
    <IconButton icon="down" label={t('memory.down', { name })} disabled={busy || last} onclick={() => onmove(1)} />
  </div>
  <div class="facts">
    <span class="chip">{tier}</span>
    <span class="chip">{memory.mode === 'always' ? t('memory.mode.always') : t('memory.mode.keyword')}</span>
    {#if range?.kind === 'gone'}
      <span class="muted">{t('memory.range.gone')}</span>
    {:else if range}
      <button class="link" title={t('memory.range.go')} onclick={go}>
        {#if range.kind === 'other'}{t('memory.range.otherChat', { title: app.chatTitle(range.chat) })}{:else if range.from === range.to}{t('memory.range.one', { from: range.from })}{:else}{t('memory.range.many', { from: range.from, to: range.to })}{/if}
      </button>
      {#if range.kind === 'here' && !range.onBranch}<span class="muted" title={t('memory.range.offBranchHint')}>{t('memory.range.offBranch')}</span>{/if}
    {/if}
    {#if memory.stale}<span class="stale" title={t('memory.staleHint')}>{t('memory.stale')}</span>{/if}
  </div>
  {#if open}
    <div class="body">
      {#if memory.stale}<p class="muted small">{t('memory.staleHint')}</p>{/if}
      <MemoryText {memory} book={memory.book_id} bind:dirty onsaved={() => void onreload()} />
      <div class="pick">
        <span>{t('memory.mode.label')}</span>
        <Select
          value={memory.mode}
          label={t('memory.mode.label')}
          disabled={busy}
          options={[
            { value: 'always', label: t('memory.mode.always') },
            { value: 'keyword', label: t('memory.mode.keyword') },
          ]}
          onchange={(v) => void change({ mode: v as MemoryMode })}
        />
        {#if memory.mode === 'keyword' && memory.keywords.length === 0}<span class="muted small">{t('memory.mode.noKeywords')}</span>{/if}
      </div>
      {#if books.length > 1}
        <div class="pick">
          <span>{t('memory.edit.book')}</span>
          <Select
            value={String(memory.book_id)}
            label={t('memory.edit.book')}
            disabled={busy}
            options={books.map((b) => ({ value: String(b.id), label: b.name }))}
            onchange={(v) => Number(v) !== memory.book_id && void change({ book_id: Number(v) })}
          />
        </div>
      {/if}
      <div class="row">
        <button aria-expanded={showVersions} onclick={() => (showVersions = !showVersions)}>{t('memory.versions.title')}</button>
        <button class="danger" disabled={busy} onclick={() => void trash('memory', memory, t('memory.edit.deleted', { name })).then(onreload)}>{t('memory.edit.delete')}</button>
      </div>
      {#if showVersions}<MemoryVersions {memory} locked={dirty} />{/if}
    </div>
  {/if}
</li>

<style>
  li { background: var(--bg-2); border-radius: var(--radius-sm); padding: 4px 6px; min-width: 0; }
  li.off .words { opacity: 0.6; text-decoration: line-through; }
  .line { display: flex; align-items: center; gap: 4px; }
  .name { flex: 1; min-width: 0; min-height: 36px; display: flex; align-items: center; gap: 4px; background: none; border: none; color: inherit; text-align: left; padding: 0 4px; font-weight: 600; }
  .words { min-width: 0; overflow-wrap: anywhere; }
  .turn { display: inline-flex; }
  .turn.open { transform: rotate(90deg); }
  .facts { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; padding: 0 4px 4px 24px; font-size: var(--text-sm); }
  .chip { font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .link { background: none; border: none; padding: 4px 0; color: var(--accent); font: inherit; text-align: left; overflow-wrap: anywhere; }
  .link:hover { text-decoration: underline; }
  .stale { color: var(--danger); }
  .body { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding: 6px 4px; }
  .pick { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; }
  .row { display: flex; flex-wrap: wrap; gap: 8px; }
  .danger { color: var(--danger); }
  .small { font-size: var(--text-sm); margin: 0; }
</style>
