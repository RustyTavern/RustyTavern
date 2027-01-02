<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One memory in a book (MEM-01): what it is and covers, its switches, and
     its text and versions once opened. One made from others (MEM-07) holds
     those. -->
<script lang="ts">
  import Icon from '../ui/Icon.svelte';
  import IconButton from '../ui/IconButton.svelte';
  import Select from '../ui/Select.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Memory, MemoryMode } from '../../lib/api/types';
  import { search } from '../../lib/chat/search.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { covered, nameOf, partsOf, type Messages } from '../../lib/memory/memory';
  import { attempt, trash, uncombine, updateMemory } from '../../lib/memory/ops';
  import MemoryPlace from './MemoryPlace.svelte';
  import MemoryRow from './MemoryRow.svelte';
  import MemoryText from './MemoryText.svelte';
  import MemoryVersions from './MemoryVersions.svelte';

  interface Props {
    memory: Memory;
    /** The chat this is shown in, or null outside of one. */
    chat: number | null;
    messages: Messages | null;
    /** The books it can be in, its own included. */
    books: { id: number; name: string }[];
    /** Every memory of its book. */
    all: Memory[];
    first?: boolean;
    last?: boolean;
    /** Null on a memory inside the one it is part of, which has no place of its own. */
    onmove?: ((by: -1 | 1) => void) | null;
    /** The one it is inside of, or one around that, is on and stands for it. */
    held?: boolean;
    /** Whether it is picked to be combined; null while nothing is being picked. */
    picked?: boolean | null;
    onpick?: (on: boolean) => void;
    /** Has the model bring an entry about a topic up to date (MEM-06). */
    onupdate?: () => Promise<void>;
    /** That update is being written or waits for review. */
    updating?: boolean;
    onreload: () => Promise<void>;
    /** Called before the page goes to the covered messages. */
    onleave?: () => void;
  }
  let { memory, chat, messages, books, all, first = false, last = false, onmove = null, held = false, picked = null, onpick, onupdate, updating = false, onreload, onleave }: Props = $props();

  let open = $state(false);
  let showVersions = $state(false);
  let showParts = $state(false);
  let dirty = $state(false);
  let busy = $state(false);

  const name = $derived(nameOf(memory) || t('memory.untitled'));
  const isTopic = $derived(memory.kind === 'topic');
  const parts = $derived(isTopic ? [] : partsOf(memory, all));
  const range = $derived(covered(memory, chat, messages));
  const tier = $derived(isTopic ? t('memory.topic.chip') : memory.tier === 1 ? t('memory.tier.scene') : memory.tier === 2 ? t('memory.tier.arc') : t('memory.tier.higher', { tier: memory.tier }));

  const deletedText = $derived(!memory.made_from.some((f) => f.turned_off) ? 'memory.edit.deleted' : memory.enabled ? 'memory.edit.deletedCombined' : 'memory.edit.deletedCombinedOff');

  async function change(patch: Parameters<typeof updateMemory>[1]) {
    busy = true;
    await attempt(() => updateMemory(memory, patch));
    // Also after a refusal, so the switches show what is stored.
    await onreload();
    busy = false;
  }

  async function update() {
    busy = true;
    await onupdate?.();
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
    {#if picked !== null}
      <input type="checkbox" aria-label={t('memory.combine.pick', { name })} bind:checked={() => picked, (on) => onpick?.(on)} />
    {:else}
      <input type="checkbox" aria-label={t('memory.on', { name })} bind:checked={() => memory.enabled, (on) => void change({ enabled: on })} disabled={busy} />
    {/if}
    <button class="name" aria-expanded={open} onclick={() => (open = !open)}><span class={['turn', { open }]}><Icon name="chevron" size={14} /></span><span class="words">{name}</span></button>
    {#if onmove && picked === null}
      <IconButton icon="up" label={t('memory.up', { name })} disabled={busy || first} onclick={() => onmove(-1)} />
      <IconButton icon="down" label={t('memory.down', { name })} disabled={busy || last} onclick={() => onmove(1)} />
    {/if}
  </div>
  <div class="facts">
    <span class="chip">{tier}</span>
    <span class="chip">{memory.mode === 'always' ? t('memory.mode.always') : t('memory.mode.keyword')}</span>
    {#if range?.kind === 'gone'}
      <span class="muted">{t('memory.range.gone')}</span>
    {:else if range}
      <button class="link" title={t('memory.range.go')} onclick={go}>
        {#if range.kind === 'other'}{t('memory.range.otherChat', { title: app.chatTitle(range.chat) })}{:else if range.from === range.to}{t('memory.range.one', { from: range.from })}{:else if range.gaps}{t('memory.range.gaps', { from: range.from, to: range.to })}{:else}{t('memory.range.many', { from: range.from, to: range.to })}{/if}
      </button>
      {#if range.kind === 'here' && !range.onBranch}<span class="muted" title={t('memory.range.offBranchHint')}>{t('memory.range.offBranch')}</span>{/if}
    {/if}
    {#if memory.stale}<span class="stale" title={t('memory.staleHint')}>{t('memory.stale')}</span>{/if}
    {#if isTopic && onupdate}<button class="link" disabled={busy || updating} title={t('memory.topic.updateHint')} aria-label={t('memory.topic.updateNamed', { name })} onclick={() => void update()}>{t('memory.topic.update')}</button>{/if}
  </div>
  {#if parts.length}
    <button class="link parts" aria-expanded={showParts} onclick={() => (showParts = !showParts)}><span class={['turn', { open: showParts }]}><Icon name="chevron" size={14} /></span>{t('memory.combine.parts', { count: parts.length })}</button>
    {#if showParts}
      <ul>
        {#each parts as p (p.id)}
          <MemoryRow memory={p} held={held || memory.enabled} {all} {chat} {messages} {books} {onreload} {onleave} />
        {/each}
      </ul>
    {/if}
  {/if}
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
      <MemoryPlace {memory} disabled={busy} onchange={(patch) => void change(patch)} />
      <!-- One that another stands for stays in its book; the server refuses to move it alone. -->
      {#if books.length > 1 && (onmove || (memory.enabled && !held))}
        <div class="pick">
          <span>{t('memory.edit.book')}</span>
          <Select
            value={String(memory.book_id)}
            label={t('memory.edit.book')}
            disabled={busy}
            options={books.map((b) => ({ value: String(b.id), label: b.name }))}
            onchange={(v) => Number(v) !== memory.book_id && void change({ book_id: Number(v) })}
          />
          {#if parts.length}<span class="muted small">{memory.enabled ? t('memory.edit.bookCombined') : t('memory.edit.bookCombinedOff')}</span>{/if}
        </div>
      {/if}
      <div class="row">
        <button aria-expanded={showVersions} onclick={() => (showVersions = !showVersions)}>{t('memory.versions.title')}</button>
        {#if onmove && !isTopic && memory.made_from.length}
          <button disabled={busy} title={t('memory.combine.undoHint')} onclick={() => void uncombine(memory, name).then(onreload)}>{t('memory.combine.undo')}</button>
        {/if}
        <button class="danger" disabled={busy} onclick={() => void trash('memory', memory, t(deletedText, { name })).then(onreload)}>{t('memory.edit.delete')}</button>
      </div>
      {#if showVersions}<MemoryVersions {memory} locked={dirty} />{/if}
    </div>
  {/if}
</li>

<style>
  li { background: var(--bg-2); border-radius: var(--radius-sm); padding: 4px 6px; min-width: 0; }
  li.off .words { color: var(--muted); text-decoration: line-through; }
  .line { display: flex; align-items: center; gap: 4px; }
  .name { flex: 1; min-width: 0; min-height: 36px; display: flex; align-items: center; gap: 4px; background: none; border: none; color: inherit; text-align: left; padding: 0 4px; font-weight: 600; }
  .words { min-width: 0; overflow-wrap: anywhere; }
  .turn { display: inline-flex; }
  .turn.open { transform: rotate(90deg); }
  .facts { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; padding: 0 4px 4px 24px; font-size: var(--text-sm); }
  .chip { font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .link { background: none; border: none; padding: 4px 0; color: var(--accent); font: inherit; text-align: left; overflow-wrap: anywhere; }
  .link:disabled { color: var(--muted); }
  .link:not(:disabled):hover { text-decoration: underline; }
  .stale { color: var(--danger); }
  .parts { display: flex; align-items: center; gap: 4px; margin-left: 24px; min-height: 36px; font-size: var(--text-sm); }
  ul { list-style: none; margin: 0 0 4px 12px; padding: 0 0 0 6px; border-left: 2px solid var(--border); display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; }
  .body { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding: 6px 4px; }
  .pick { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; }
  .row { display: flex; flex-wrap: wrap; gap: 8px; }
  .danger { color: var(--danger); }
  .small { font-size: var(--text-sm); margin: 0; }
</style>
