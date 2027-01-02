<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The lorebook embedded in a card. Fields this editor does not show are
     kept as they are, so a card from another app round-trips unchanged. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { asBook, newEntry, splitList, strings, type Book, type BookEntry } from '../../lib/library/editor';

  interface Props {
    value: unknown;
    onchange: (b: Book | undefined) => void;
    /** An entry to bring into view; a new object asks again. */
    focus?: { index: number } | null;
  }
  let { value, onchange, focus = null }: Props = $props();

  const book = $derived(asBook(value));
  const loaded = $derived(!!book);
  let root = $state<HTMLElement>();
  let lit = $state(-1);

  // Runs when asked and once the card has loaded, not on every keystroke.
  $effect(() => {
    if (!focus || !loaded || !root) return;
    const el = root.querySelectorAll('.entry')[focus.index];
    if (!el) return;
    lit = focus.index;
    el.scrollIntoView({ block: 'center' });
  });

  function update(f: (b: Book) => void) {
    const next: Book = book ? ($state.snapshot(book) as Book) : { entries: [] };
    f(next);
    onchange(next);
  }

  function set(i: number, patch: Partial<BookEntry>) {
    update((b) => Object.assign(b.entries[i]!, patch));
  }

  function add() {
    update((b) => b.entries.push(newEntry(b.entries.length ? Math.max(...b.entries.map((e) => Number(e.insertion_order) || 0)) + 10 : 100)));
  }

  async function remove(i: number) {
    if (!await askConfirm(t('library.lorebook.removeEntryConfirm'))) return;
    update((b) => b.entries.splice(i, 1));
  }

  async function removeBook() {
    if (!await askConfirm(t('library.lorebook.removeConfirm'))) return;
    onchange(undefined);
  }
</script>

{#if !book}
  <p class="muted small">{t('library.lorebook.none')}</p>
  <button onclick={() => onchange({ entries: [] })}>{t('library.lorebook.add')}</button>
{:else}
  <div class="book" bind:this={root}>
  <label class="row">
    <span>{t('library.lorebook.name')}</span>
    <input value={typeof book.name === 'string' ? book.name : ''} oninput={(e) => update((b) => (b.name = e.currentTarget.value))} />
  </label>
  {#each book.entries as entry, i (i)}
    <div class={['entry', { off: entry.enabled === false, lit: lit === i }]}>
      <div class="head">
        <input
          class="title"
          placeholder={t('library.lorebook.entryName')}
          value={typeof entry.comment === 'string' ? entry.comment : typeof entry.name === 'string' ? entry.name : ''}
          oninput={(e) => set(i, { comment: e.currentTarget.value })}
          aria-label={t('library.lorebook.entryName')}
        />
        <label><input type="checkbox" checked={entry.enabled !== false} onchange={(e) => set(i, { enabled: e.currentTarget.checked })} /> {t('library.lorebook.on')}</label>
        <label title={t('library.lorebook.alwaysHint')}><input type="checkbox" checked={entry.constant === true} onchange={(e) => set(i, { constant: e.currentTarget.checked })} /> {t('library.lorebook.always')}</label>
        <button class="icon" onclick={() => remove(i)} aria-label={t('library.lorebook.removeEntry')}>✕</button>
      </div>
      <label class="row">
        <span>{t('library.lorebook.keys')}</span>
        <input placeholder={t('library.lorebook.keysHint')} value={strings(entry.keys).join(', ')} onchange={(e) => set(i, { keys: splitList(e.currentTarget.value) })} />
      </label>
      <label class="row">
        <span>{t('library.lorebook.alsoNeeds')}</span>
        <input
          placeholder={t('library.lorebook.alsoNeedsHint')}
          value={strings(entry.secondary_keys).join(', ')}
          onchange={(e) => {
            const keys = splitList(e.currentTarget.value);
            set(i, { secondary_keys: keys, selective: keys.length > 0 });
          }}
        />
      </label>
      <ExpandBox label={t('library.lorebook.text')}><textarea rows="4" value={typeof entry.content === 'string' ? entry.content : ''} oninput={(e) => set(i, { content: e.currentTarget.value })} aria-label={t('library.lorebook.text')}></textarea></ExpandBox>
      <div class="opts">
        <label>{t('library.lorebook.order')} <input type="number" value={Number(entry.insertion_order) || 0} onchange={(e) => set(i, { insertion_order: Number(e.currentTarget.value) || 0 })} /></label>
        <label>
          {t('library.lorebook.place')}
          <Select
            value={entry.position === 'after_char' ? 'after_char' : 'before_char'}
            options={[{ value: 'before_char', label: t('library.lorebook.before') }, { value: 'after_char', label: t('library.lorebook.after') }]}
            onchange={(v) => set(i, { position: v })}
          />
        </label>
        <label><input type="checkbox" checked={entry.case_sensitive === true} onchange={(e) => set(i, { case_sensitive: e.currentTarget.checked })} /> {t('library.lorebook.matchCase')}</label>
      </div>
    </div>
  {/each}
  <div class="foot">
    <button onclick={add}>{t('library.lorebook.addEntry')}</button>
    <span class="grow"></span>
    <button class="danger" onclick={removeBook}>{t('library.lorebook.remove')}</button>
  </div>
  </div>
{/if}

<style>
  .small { font-size: var(--text-sm); }
  .row { display: grid; grid-template-columns: 90px 1fr; gap: 8px; align-items: center; font-size: var(--text-md); }
  .entry { border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px; display: grid; gap: 6px; }
  .book { display: contents; }
  .entry.lit { outline: 2px solid var(--accent); }
  .entry.off :is(input, textarea) { color: var(--muted); }
  .head { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; font-size: var(--text-md); }
  .title { flex: 1; min-width: 140px; font-weight: 600; }
  .opts { display: flex; gap: 12px; flex-wrap: wrap; font-size: var(--text-md); align-items: center; }
  .opts input[type='number'] { width: 70px; }
  textarea { width: 100%; resize: vertical; font: inherit; }
  .foot { display: flex; gap: 8px; }
  .grow { flex: 1; }
  .danger { color: var(--danger); }
</style>
