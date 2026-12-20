<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Library tags on one character: remove with ✕, add by typing a name
     (an existing tag, or a new one). Saved at once, not with the card. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { library } from '../../lib/library/library.svelte';

  let { characterId }: { characterId: number } = $props();

  let input = $state('');
  let busy = $state(false);
  const listId = `tags-${Math.random().toString(36).slice(2)}`;

  const tags = $derived(
    (library.byId(characterId)?.tags ?? []).map((id) => library.tag(id)).filter((t) => t !== undefined),
  );
  const suggestions = $derived(library.tags.filter((t) => !tags.includes(t)).map((t) => t.name));

  async function add() {
    const name = input.trim();
    if (!name || busy) return;
    busy = true;
    try {
      const lower = name.toLowerCase();
      const tag = library.tags.find((t) => t.name.toLowerCase() === lower) ?? (await library.createTag(name));
      await library.assign(tag.id, [characterId], true);
      input = '';
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function remove(tagId: number) {
    try {
      await library.assign(tagId, [characterId], false);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }
</script>

<div class="tags">
  {#each tags as t (t.id)}
    <span class="chip" style:--chip={t.color ?? undefined}>
      {#if t.kind === 'folder'}<span aria-label="folder">▸</span>{/if}{t.name}{#if t.review}<span class="pend" title="New from an import, waiting for review on the Tags page">•</span>{/if}
      <button class="x" onclick={() => remove(t.id)} aria-label="Remove tag {t.name}">✕</button>
    </span>
  {/each}
  <input
    list={listId}
    placeholder="Add a tag"
    bind:value={input}
    disabled={busy}
    onkeydown={(e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        void add();
      }
    }}
    onchange={() => {
      if (suggestions.includes(input)) void add();
    }}
    aria-label="Add a tag"
  />
  <datalist id={listId}>
    {#each suggestions as s (s)}<option value={s}></option>{/each}
  </datalist>
</div>

<style>
  .pend { color: var(--accent); margin-left: 2px; }
  .tags { display: flex; gap: 4px; flex-wrap: wrap; align-items: center; }
  .chip { font-size: 12px; padding: 1px 4px 1px 8px; border-radius: 12px; border: 1px solid var(--chip, var(--border)); display: inline-flex; gap: 2px; align-items: center; }
  .x { background: none; border: none; padding: 0 4px; font-size: 11px; cursor: pointer; color: inherit; }
  input { min-width: 120px; flex: 1; font-size: 13px; }
</style>
