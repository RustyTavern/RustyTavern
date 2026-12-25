<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One memory book with its memories in story order (MEM-01), in a chat's
     Memories panel and on the memory books page. -->
<script lang="ts">
  import { tick } from 'svelte';
  import Select from '../ui/Select.svelte';
  import { app } from '../../lib/app.svelte';
  import type { FullMemoryBook } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { parsePriority } from '../../lib/library/lorebookLinks';
  import { alwaysTokens, moved, type Messages } from '../../lib/memory/memory';
  import { attempt, trash, updateBook, updateMemory } from '../../lib/memory/ops';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import MemoryRow from './MemoryRow.svelte';
  import MemoryText from './MemoryText.svelte';

  interface Props {
    full: FullMemoryBook;
    chat?: number | null;
    messages?: Messages | null;
    books: { id: number; name: string }[];
    /** Where the book can be put. The place it is in must be one of them. */
    places: { value: string; label: string }[];
    onreload: () => Promise<void>;
    onleave?: () => void;
  }
  let { full, chat = null, messages = null, books, places, onreload, onleave }: Props = $props();

  const book = $derived(full.book);
  const tokens = $derived(alwaysTokens(full.memories, chat, messages));
  let adding = $state(false);
  let busy = $state(false);
  let root: HTMLElement | undefined = $state();

  async function change(patch: Parameters<typeof updateBook>[1]): Promise<void> {
    busy = true;
    await attempt(() => updateBook(book, patch));
    await onreload();
    busy = false;
  }

  async function rename() {
    const name = await askText(t('memory.book.renamePrompt'), { value: book.name });
    if (name && name !== book.name) await change({ name });
  }

  async function setPriority(input: HTMLInputElement) {
    const p = parsePriority(input.value) ?? undefined;
    if (p === undefined) app.toast(t('memory.book.priorityInvalid'), 'error');
    else if (p !== book.priority) await change({ priority: p });
    // A refused number gives way to the stored one.
    input.value = String(book.priority);
  }

  async function remove() {
    const { name } = book;
    if (!(await askConfirm(t('memory.book.deleteConfirm', { name, count: full.memories.length }), { confirm: t('memory.book.delete') }))) return;
    await trash('memory_book', book, t('memory.book.deleted', { name }));
    await onreload();
  }

  // One after the other, so pressing twice quickly moves it two places.
  let moving: Promise<void> = Promise.resolve();
  function move(id: number, by: -1 | 1) {
    moving = moving.then(() => moveNow(id, by));
  }

  async function moveNow(id: number, by: -1 | 1) {
    const from = full.memories.findIndex((m) => m.id === id);
    const at = document.activeElement;
    await attempt(async () => {
      for (const o of moved(full.memories, from, from + by)) {
        const m = full.memories.find((x) => x.id === o.id);
        if (m) await updateMemory(m, { order: o.order });
      }
    });
    await onreload();
    await tick();
    // Moving the row takes the focus off its button, and at an end the button is off.
    const now = document.activeElement;
    if (now !== at && now !== document.body) return;
    const [up, down] = root?.querySelectorAll<HTMLButtonElement>(`[data-memory="${id}"] .line .ib`) ?? [];
    const [same, other] = by < 0 ? [up, down] : [down, up];
    (same?.disabled ? other : same)?.focus();
  }
</script>

<section bind:this={root} aria-label={book.name} data-book={book.id}>
  <header>
    <h3>{book.name}</h3>
    {#if tokens}<span class="muted small">{t('memory.tokens.book', { count: tokens })}</span>{/if}
  </header>
  <div class="tools">
    <Select value={book.scope} label={t('memory.book.placeOf', { name: book.name })} disabled={busy || places.length < 2} options={places} onchange={(scope) => scope !== book.scope && void change({ scope })} />
    <label class="prio" title={t('memory.book.priorityHint')}>
      {t('memory.book.priority')}
      <input type="number" step="1" value={book.priority} disabled={busy} aria-label={t('memory.book.priorityOf', { name: book.name })} onchange={(e) => setPriority(e.currentTarget)} />
    </label>
    <button disabled={busy} aria-label={t('memory.book.renameNamed', { name: book.name })} onclick={rename}>{t('memory.book.rename')}</button>
    {#if app.stEnabled}<a class="button" href="/api/memory/books/{book.id}/export" download title={t('memory.book.exportHint')} aria-label={t('memory.book.exportNamed', { name: book.name })}>{t('memory.book.export')}</a>{/if}
    <button class="danger" disabled={busy} aria-label={t('memory.book.deleteNamed', { name: book.name })} onclick={remove}>{t('memory.book.delete')}</button>
  </div>
  {#if full.memories.length === 0}
    <p class="muted small">{t('memory.book.empty')}</p>
  {:else}
    <ol>
      {#each full.memories as m, i (m.id)}
        <MemoryRow memory={m} {chat} {messages} {books} first={i === 0} last={i === full.memories.length - 1} onmove={(by) => move(m.id, by)} {onreload} {onleave} />
      {/each}
    </ol>
  {/if}
  {#if adding}
    <MemoryText memory={null} book={book.id} onsaved={() => ((adding = false), void onreload())} oncancel={() => (adding = false)} />
  {:else}
    <div><button aria-label={t('memory.addTo', { name: book.name })} onclick={() => (adding = true)}>{t('memory.add')}</button></div>
  {/if}
</section>

<style>
  section { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; border: 1px solid var(--border); border-radius: var(--radius-md); padding: 10px; min-width: 0; }
  header { display: flex; flex-wrap: wrap; align-items: baseline; gap: 2px 10px; }
  h3 { margin: 0; font-size: var(--text-base); overflow-wrap: anywhere; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .tools { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; font-size: var(--text-md); }
  .tools :global(.select) { max-width: 100%; }
  .prio { display: inline-flex; align-items: center; gap: 4px; }
  .prio input { width: 5em; }
  .button { padding: 6px 12px; border: 1px solid var(--border); border-radius: var(--radius-md); color: inherit; text-decoration: none; background: var(--panel-2); }
  .danger { color: var(--danger); }
  ol { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
</style>
