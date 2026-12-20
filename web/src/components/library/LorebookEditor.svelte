<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The lorebook embedded in a card. Fields this editor does not show are
     kept as they are, so a card from another app round-trips unchanged. -->
<script lang="ts">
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

  function remove(i: number) {
    if (!confirm('Remove this entry from the lorebook?')) return;
    update((b) => b.entries.splice(i, 1));
  }

  function removeBook() {
    if (!confirm('Remove the whole lorebook from this card? Older versions keep it.')) return;
    onchange(undefined);
  }
</script>

{#if !book}
  <p class="muted small">This card has no lorebook.</p>
  <button onclick={() => onchange({ entries: [] })}>Add a lorebook</button>
{:else}
  <div class="book" bind:this={root}>
  <label class="row">
    <span>Name</span>
    <input value={typeof book.name === 'string' ? book.name : ''} oninput={(e) => update((b) => (b.name = e.currentTarget.value))} />
  </label>
  {#each book.entries as entry, i (i)}
    <div class={['entry', { off: entry.enabled === false, lit: lit === i }]}>
      <div class="head">
        <input
          class="title"
          placeholder="Entry name"
          value={typeof entry.comment === 'string' ? entry.comment : typeof entry.name === 'string' ? entry.name : ''}
          oninput={(e) => set(i, { comment: e.currentTarget.value })}
          aria-label="Entry name"
        />
        <label><input type="checkbox" checked={entry.enabled !== false} onchange={(e) => set(i, { enabled: e.currentTarget.checked })} /> On</label>
        <label title="Always in the prompt, no keys needed"><input type="checkbox" checked={entry.constant === true} onchange={(e) => set(i, { constant: e.currentTarget.checked })} /> Always</label>
        <button class="icon" onclick={() => remove(i)} aria-label="Remove entry">✕</button>
      </div>
      <label class="row">
        <span>Keys</span>
        <input placeholder="comma separated" value={strings(entry.keys).join(', ')} onchange={(e) => set(i, { keys: splitList(e.currentTarget.value) })} />
      </label>
      <label class="row">
        <span>Also needs</span>
        <input
          placeholder="optional, comma separated"
          value={strings(entry.secondary_keys).join(', ')}
          onchange={(e) => {
            const keys = splitList(e.currentTarget.value);
            set(i, { secondary_keys: keys, selective: keys.length > 0 });
          }}
        />
      </label>
      <textarea rows="4" value={typeof entry.content === 'string' ? entry.content : ''} oninput={(e) => set(i, { content: e.currentTarget.value })} aria-label="Entry text"></textarea>
      <div class="opts">
        <label>Order <input type="number" value={Number(entry.insertion_order) || 0} onchange={(e) => set(i, { insertion_order: Number(e.currentTarget.value) || 0 })} /></label>
        <label>
          Place
          <select value={entry.position === 'after_char' ? 'after_char' : 'before_char'} onchange={(e) => set(i, { position: e.currentTarget.value })}>
            <option value="before_char">Before the character</option>
            <option value="after_char">After the character</option>
          </select>
        </label>
        <label><input type="checkbox" checked={entry.case_sensitive === true} onchange={(e) => set(i, { case_sensitive: e.currentTarget.checked })} /> Match case</label>
      </div>
    </div>
  {/each}
  <div class="foot">
    <button onclick={add}>Add an entry</button>
    <span class="grow"></span>
    <button class="danger" onclick={removeBook}>Remove lorebook</button>
  </div>
  </div>
{/if}

<style>
  .small { font-size: 12px; }
  .row { display: grid; grid-template-columns: 90px 1fr; gap: 8px; align-items: center; font-size: 13px; }
  .entry { border: 1px solid var(--border); border-radius: 8px; padding: 8px; display: grid; gap: 6px; }
  .book { display: contents; }
  .entry.lit { outline: 2px solid var(--accent); }
  .entry.off { opacity: 0.6; }
  .head { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; font-size: 13px; }
  .title { flex: 1; min-width: 140px; font-weight: 600; }
  .opts { display: flex; gap: 12px; flex-wrap: wrap; font-size: 13px; align-items: center; }
  .opts input[type='number'] { width: 70px; }
  textarea { width: 100%; resize: vertical; font: inherit; }
  .foot { display: flex; gap: 8px; }
  .grow { flex: 1; }
  .danger { color: var(--danger, #e06c6c); }
</style>
