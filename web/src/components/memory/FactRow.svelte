<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One fact or relationship of a character (MEM-08): what it says, about
     whom, the message it is from, its switch, and its text and versions once
     opened. -->
<script lang="ts">
  import Icon from '../ui/Icon.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Memory } from '../../lib/api/types';
  import { search } from '../../lib/chat/search.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { covered, endedHere, lineOf, type Messages, nameOf, origin } from '../../lib/memory/memory';
  import { attempt, toCharacter, trash, updateMemory } from '../../lib/memory/ops';
  import MemoryText from './MemoryText.svelte';
  import MemoryVersions from './MemoryVersions.svelte';

  interface Props {
    item: Memory;
    /** The name of whom it is about. */
    character: string;
    /** It is in a chat's or group's book, so it can go to the character's own. */
    movable: boolean;
    chat: number | null;
    messages: Messages | null;
    onreload: () => Promise<void>;
    onleave?: () => void;
  }
  let { item, character, movable, chat, messages, onreload, onleave }: Props = $props();

  let open = $state(false);
  let showVersions = $state(false);
  let dirty = $state(false);
  let busy = $state(false);

  const said = $derived(lineOf(item));
  const from = $derived(covered(origin(item.learned_from), chat, messages));

  const past = $derived(endedHere(item, chat, messages));
  const ends = $derived(
    item.ended.map((e) => {
      const at = covered(origin(e), chat, messages);
      if (at?.kind === 'other') return t('memory.facts.ended.otherChat', { title: app.chatTitle(at.chat) });
      if (at?.kind === 'here') return t(at.onBranch ? 'memory.facts.ended.here' : 'memory.facts.ended.branch', { number: at.from });
      return at ? t('memory.facts.ended.deleted') : '';
    }),
  );

  async function run(change: Promise<unknown>) {
    busy = true;
    await change;
    // Also after a refusal, so this shows what is stored.
    await onreload();
    busy = false;
  }

  const again = () => updateMemory(item, { ended: item.ended.filter((e) => !past.includes(e)) });

  function go() {
    if (from?.kind === 'here') search.jump(chat!, from.first);
    else if (from?.kind === 'other') search.jump(from.chat, from.first);
    onleave?.();
  }
</script>

<li class={{ off: !item.enabled || past.length > 0 }} data-memory={item.id}>
  <div class="line">
    <input type="checkbox" aria-label={t('memory.on', { name: said })} bind:checked={() => item.enabled, (on) => void run(attempt(() => updateMemory(item, { enabled: on })))} disabled={busy} />
    <button class="name" aria-expanded={open} onclick={() => (open = !open)}><span class={['turn', { open }]}><Icon name="chevron" size={14} /></span><span class="words">{said}</span></button>
  </div>
  <div class="facts">
    <span class="chip">{character}</span>
    {#if from?.kind === 'gone'}
      <span class="muted">{t('memory.range.gone')}</span>
    {:else if from}
      <button class="link" title={t('memory.facts.go')} onclick={go}>{from.kind === 'other' ? t('memory.range.otherChat', { title: app.chatTitle(from.chat) }) : t('memory.range.one', { from: from.from })}</button>
      {#if from.kind === 'here' && !from.onBranch}<span class="muted">{t('memory.range.offBranch')}</span>{/if}
    {/if}
    {#each ends as said, i (i)}
      {#if said}<span class="muted" title={t('memory.facts.ended.hint')}>{said}</span>{/if}
    {/each}
    {#if item.stale}<span class="stale" title={t('memory.facts.staleHint')}>{t('memory.stale')}</span>{/if}
  </div>
  {#if open}
    <div class="body">
      {#if item.ended.length}<p class="muted small">{t('memory.facts.ended.hint')}</p>{/if}
      {#if item.stale}<p class="muted small">{t('memory.facts.staleHint')}</p>{/if}
      <MemoryText memory={item} book={item.book_id} bind:dirty onsaved={() => void onreload()} />
      <div class="row">
        <button aria-expanded={showVersions} onclick={() => (showVersions = !showVersions)}>{t('memory.versions.title')}</button>
        {#if past.length}<button disabled={busy} title={t('memory.facts.ended.undoHint')} onclick={() => void run(attempt(again))}>{t('memory.facts.ended.undo')}</button>{/if}
        {#if movable && item.character_id !== null && !item.ended.length}<button disabled={busy} title={t('memory.facts.toCharacterHint')} onclick={() => void run(toCharacter(item, character))}>{t('memory.facts.toCharacter', { name: character })}</button>{/if}
        <button class="danger" disabled={busy} onclick={() => void run(trash('memory', item, t('memory.edit.deleted', { name: nameOf(item) })))}>{t('memory.facts.delete')}</button>
      </div>
      {#if showVersions}<MemoryVersions memory={item} locked={dirty} />{/if}
    </div>
  {/if}
</li>

<style>
  li { background: var(--bg-2); border-radius: var(--radius-sm); padding: 4px 6px; min-width: 0; }
  li.off .words { color: var(--muted); text-decoration: line-through; }
  .line { display: flex; align-items: center; gap: 4px; }
  .name { flex: 1; min-width: 0; min-height: 36px; display: flex; align-items: center; gap: 4px; background: none; border: none; color: inherit; text-align: left; padding: 0 4px; }
  .words { min-width: 0; overflow-wrap: anywhere; }
  .turn { display: inline-flex; }
  .turn.open { transform: rotate(90deg); }
  .facts { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; padding: 0 4px 4px 24px; font-size: var(--text-sm); }
  .chip { font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .link { background: none; border: none; padding: 4px 0; color: var(--accent); font: inherit; text-align: left; overflow-wrap: anywhere; }
  .link:hover { text-decoration: underline; }
  .stale { color: var(--danger); }
  .body { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding: 6px 4px; }
  .row { display: flex; flex-wrap: wrap; gap: 8px; }
  .danger { color: var(--danger); }
  .small { font-size: var(--text-sm); margin: 0; }
</style>
