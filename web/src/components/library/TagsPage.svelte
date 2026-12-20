<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Library tags (TAG-01): rename, folder or plain, colors, delete to the
     trash. Each change is saved at once with the tag's revision. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TagInfo, TrashTarget, UpdateTag } from '../../lib/api/types';
  import { tagCounts } from '../../lib/library/filter';
  import { library } from '../../lib/library/library.svelte';

  let q = $state('');
  let newName = $state('');

  onMount(() => {
    void library.ensure().catch(() => undefined);
  });

  const counts = $derived(tagCounts(library.characters));
  const shown = $derived(
    library.tags
      .filter((t) => t.name.toLowerCase().includes(q.trim().toLowerCase()))
      .sort((a, b) => Number(b.kind === 'folder') - Number(a.kind === 'folder') || a.name.localeCompare(b.name)),
  );

  async function change(t: TagInfo, patch: Omit<UpdateTag, 'op_id' | 'base_rev'>) {
    try {
      await library.updateTag(t, patch);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function rename(t: TagInfo, name: string) {
    const v = name.trim();
    if (!v || v === t.name) return;
    void change(t, { name: v });
  }

  async function create() {
    const name = newName.trim();
    if (!name) return;
    try {
      await library.createTag(name);
      newName = '';
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function remove(t: TagInfo) {
    const n = counts.get(t.id) ?? 0;
    const on = n ? ` It is on ${n} ${n === 1 ? 'character' : 'characters'}; they keep everything else.` : '';
    if (!confirm(`Move the tag "${t.name}" to the trash?${on} You can restore it from the trash.`)) return;
    const body: TrashTarget = { op_id: newOpId(), kind: 'tag', id: t.id, base_rev: t.rev };
    try {
      await http.post('/api/trash/delete', body);
      library.forgetTag(t.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }
</script>

<div class="tags-page">
  <div class="tools">
    <input type="search" placeholder="Find a tag" bind:value={q} aria-label="Find a tag" />
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void create();
      }}
    >
      <input placeholder="New tag name" bind:value={newName} aria-label="New tag name" />
      <button type="submit" disabled={!newName.trim()}>Add tag</button>
    </form>
  </div>

  {#if !library.loaded}
    <p class="muted">Loading tags…</p>
  {:else if library.tags.length === 0}
    <p class="muted">No tags yet. Add one here or from a character's editor.</p>
  {:else}
    <p class="muted small">
      {library.tags.length} tags. Folder tags are listed first on the Characters page. Colors show on the chips.
    </p>
    <ul>
      {#each shown as t (t.id)}
        <li>
          <span class="swatch" style:background={t.color ?? 'transparent'} aria-hidden="true"></span>
          <input class="name" value={t.name} onchange={(e) => rename(t, e.currentTarget.value)} aria-label="Name of {t.name}" />
          <span class="muted small count">{counts.get(t.id) ?? 0}</span>
          <label class="small">
            <input type="checkbox" checked={t.kind === 'folder'} onchange={(e) => change(t, { folder: e.currentTarget.checked })} />
            Folder
          </label>
          <input type="color" value={t.color ?? '#888888'} onchange={(e) => change(t, { color: e.currentTarget.value })} aria-label="Color of {t.name}" />
          {#if t.color}<button class="link" onclick={() => change(t, { color: null })}>No color</button>{/if}
          <button class="icon" onclick={() => remove(t)} aria-label="Move {t.name} to the trash">✕</button>
        </li>
      {:else}
        <li class="muted">No tag matches “{q}”.</li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .tags-page { display: grid; gap: 10px; padding: 12px; max-width: 760px; margin: 0 auto; }
  .tools { display: flex; gap: 8px; flex-wrap: wrap; }
  .tools input[type='search'] { flex: 1; min-width: 160px; }
  form { display: flex; gap: 6px; }
  .small { font-size: 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .swatch { width: 12px; height: 12px; border-radius: 50%; border: 1px solid var(--border); flex: none; }
  .name { flex: 1; min-width: 140px; }
  .count { min-width: 3ch; text-align: right; }
  input[type='color'] { width: 32px; height: 24px; padding: 0; border: none; background: none; }
  .link { background: none; border: none; color: var(--accent); font-size: 12px; cursor: pointer; padding: 0 4px; }
</style>
