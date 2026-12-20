<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Library tags (TAG-01, TAG-03): rename, folder or plain, colors. Merge
     and delete go to the trash and leave a rule that later imports follow;
     the rules are listed at the bottom and can be removed. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TagInfo, UpdateTag } from '../../lib/api/types';
  import { tagCounts } from '../../lib/library/filter';
  import { library } from '../../lib/library/library.svelte';
  import TagReview from './TagReview.svelte';
  import TagSuggestions from './TagSuggestions.svelte';

  interface Rule {
    id: number;
    key: string;
    name: string;
    action: string;
    target_tag_id: number | null;
    created_at: number;
  }

  let q = $state('');
  let newName = $state('');
  let picked = $state<Set<number>>(new Set());
  let into = $state<number | null>(null);
  let busy = $state(false);
  let rules = $state<Rule[] | null>(null);

  onMount(() => {
    void library.ensure().catch(() => undefined);
  });

  async function loadRules() {
    try {
      rules = await http.get<Rule[]>('/api/tags/rules');
    } catch {
      rules = null;
    }
  }

  $effect(() => {
    void library.rulesRev;
    void loadRules();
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

  const tagName = (id: number | null) => library.tags.find((t) => t.id === id)?.name ?? 'a removed tag';
  const pickedTags = $derived(library.tags.filter((t) => picked.has(t.id)));
  // Merge into the selected tag on the most characters unless one is chosen.
  const target = $derived(
    pickedTags.some((t) => t.id === into)
      ? into
      : ([...pickedTags].sort((a, b) => (counts.get(b.id) ?? 0) - (counts.get(a.id) ?? 0))[0]?.id ?? null),
  );

  function toggle(id: number, on: boolean) {
    const next = new Set(picked);
    if (on) next.add(id);
    else next.delete(id);
    picked = next;
  }

  const cards = (n: number) => `${n.toLocaleString()} ${n === 1 ? 'character' : 'characters'}`;

  async function merge() {
    if (target === null || pickedTags.length < 2) return;
    const from = pickedTags.filter((t) => t.id !== target);
    const names = from.map((t) => `"${t.name}"`).join(', ');
    if (!confirm(`Merge ${names} into "${tagName(target)}"? Their characters get "${tagName(target)}", the merged tags go to the trash, and later imports file these names under "${tagName(target)}".`)) return;
    busy = true;
    try {
      const r = await http.post<{ links_added: number }>('/api/tags/merge', { op_id: newOpId(), from: from.map((t) => t.id), into: target });
      picked = new Set();
      into = null;
      await library.load();
      app.toast(`Merged into "${tagName(target)}"; ${cards(r.links_added)} gained it.`);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function remove(tags: TagInfo[]) {
    if (!tags.length) return;
    const n = new Set(library.characters.filter((c) => c.tags.some((id) => tags.some((t) => t.id === id))).map((c) => c.id)).size;
    const what = tags.length === 1 ? `the tag "${tags[0]!.name}"` : `${tags.length} tags`;
    const on = n ? ` ${cards(n)} lose ${tags.length === 1 ? 'it' : 'them'} and keep everything else.` : '';
    if (!confirm(`Delete ${what}?${on} Later imports leave ${tags.length === 1 ? 'this name' : 'these names'} off. You can restore from the trash.`)) return;
    busy = true;
    try {
      await http.post('/api/tags/delete', { op_id: newOpId(), ids: tags.map((t) => t.id) });
      for (const t of tags) library.forgetTag(t.id);
      picked = new Set([...picked].filter((id) => !tags.some((t) => t.id === id)));
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function removeRule(r: Rule) {
    try {
      await http.post(`/api/tags/rules/${r.id}/remove`, { op_id: newOpId() });
      rules = (rules ?? []).filter((x) => x.id !== r.id);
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

  <TagReview />

  {#if !library.loaded}
    <p class="muted">Loading tags…</p>
  {:else if library.tags.length === 0}
    <p class="muted">No tags yet. Add one here or from a character's editor.</p>
  {:else}
    <p class="muted small">
      {library.tags.length} tags. Folder tags are listed first on the Characters page. Colors show on the chips.
    </p>
    {#if pickedTags.length}
      <div class="bulk" role="region" aria-label="Selected tags">
        <span class="small">{pickedTags.length} selected</span>
        {#if pickedTags.length > 1}
          <label class="small">
            Merge into
            <select value={String(target)} onchange={(e) => (into = Number(e.currentTarget.value))} aria-label="Tag to keep">
              {#each pickedTags as t (t.id)}<option value={String(t.id)}>{t.name} ({counts.get(t.id) ?? 0})</option>{/each}
            </select>
          </label>
          <button onclick={merge} disabled={busy}>Merge</button>
        {/if}
        <button onclick={() => remove(pickedTags)} disabled={busy}>Delete</button>
        <button class="link" onclick={() => (picked = new Set())}>Clear</button>
      </div>
    {/if}
    <ul>
      {#each shown as t (t.id)}
        <li>
          <input type="checkbox" checked={picked.has(t.id)} onchange={(e) => toggle(t.id, e.currentTarget.checked)} aria-label="Select {t.name}" />
          <span class="swatch" style:background={t.color ?? 'transparent'} aria-hidden="true"></span>
          {#if t.review}<span class="new small" title="From an imported card, waiting for review above">new</span>{/if}
          <input class="name" value={t.name} onchange={(e) => rename(t, e.currentTarget.value)} aria-label="Name of {t.name}" />
          <span class="muted small count">{counts.get(t.id) ?? 0}</span>
          <label class="small">
            <input type="checkbox" checked={t.kind === 'folder'} onchange={(e) => change(t, { folder: e.currentTarget.checked })} />
            Folder
          </label>
          <input type="color" value={t.color ?? '#888888'} onchange={(e) => change(t, { color: e.currentTarget.value })} aria-label="Color of {t.name}" />
          {#if t.color}<button class="link" onclick={() => change(t, { color: null })}>No color</button>{/if}
          <button class="icon" onclick={() => remove([t])} aria-label="Delete {t.name}">✕</button>
        </li>
      {:else}
        <li class="muted">No tag matches “{q}”.</li>
      {/each}
    </ul>
  {/if}

  {#if library.loaded && library.tags.length > 1}<TagSuggestions />{/if}

  {#if rules?.length}
    <section class="rules">
      <h3>Import rules</h3>
      <p class="muted small">Saved by merges and deletes. Each import from SillyTavern follows them; spelling variants of a name count as the same name. Removing a rule changes nothing already imported.</p>
      <ul>
        {#each rules as r (r.id)}
          <li>
            <span class="name-ro">{r.name}</span>
            <span class="small muted">{r.action === 'merge' ? `filed under "${tagName(r.target_tag_id)}"` : 'left off'}</span>
            <span class="grow"></span>
            <button class="link" onclick={() => removeRule(r)}>Remove</button>
          </li>
        {/each}
      </ul>
    </section>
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
  .new { border: 1px solid var(--accent); color: var(--accent); border-radius: 999px; padding: 0 6px; }
  .bulk { position: sticky; top: 0; z-index: 1; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 6px 8px; background: var(--bg); border: 1px solid var(--accent); border-radius: var(--radius); }
  .rules { display: grid; gap: 6px; margin-top: 12px; }
  .rules h3 { margin: 0; font-size: 14px; }
  .name-ro { min-width: 140px; }
  .grow { flex: 1; }
  .link { background: none; border: none; color: var(--accent); font-size: 12px; cursor: pointer; padding: 0 4px; }
</style>
