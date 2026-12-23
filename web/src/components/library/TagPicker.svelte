<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Library tags on one character: remove with ✕, add by typing a name
     (an existing tag, or a new one). Saved at once, not with the card. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { library } from '../../lib/library/library.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { characterId }: { characterId: number } = $props();

  let input = $state('');
  let busy = $state(false);
  const listId = `tags-${Math.random().toString(36).slice(2)}`;

  const tags = $derived(
    (library.byId(characterId)?.tags ?? []).map((id) => library.tag(id)).filter((x) => x !== undefined),
  );
  const suggestions = $derived(library.tags.filter((x) => !tags.includes(x)).map((x) => x.name));

  async function add() {
    const name = input.trim();
    if (!name || busy) return;
    busy = true;
    try {
      const lower = name.toLowerCase();
      const tag = library.tags.find((x) => x.name.toLowerCase() === lower) ?? (await library.createTag(name));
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
  {#each tags as tag (tag.id)}
    <span class="chip" style:--chip={tag.color ?? undefined}>
      {#if tag.kind === 'folder'}<span aria-label={t('tags.picker.folder')}>▸</span>{/if}{tag.name}{#if tag.review}<span class="pend" title={t('tags.picker.pending')}>•</span>{/if}
      <button class="x" onclick={() => remove(tag.id)} aria-label={t('tags.picker.remove', { name: tag.name })}>✕</button>
    </span>
  {/each}
  <input
    list={listId}
    placeholder={t('tags.picker.add')}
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
    aria-label={t('tags.picker.add')}
  />
  <datalist id={listId}>
    {#each suggestions as s (s)}<option value={s}></option>{/each}
  </datalist>
</div>

<style>
  .pend { color: var(--accent); margin-left: 2px; }
  .tags { display: flex; gap: 4px; flex-wrap: wrap; align-items: center; }
  .chip { font-size: var(--text-sm); padding: 1px 4px 1px 8px; border-radius: var(--radius); border: 1px solid var(--chip, var(--border)); display: inline-flex; gap: 2px; align-items: center; }
  .x { background: none; border: none; padding: 0 4px; font-size: var(--text-xs); cursor: pointer; color: inherit; }
  input { min-width: 120px; flex: 1; font-size: var(--text-md); }
</style>
