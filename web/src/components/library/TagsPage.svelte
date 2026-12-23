<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Library tags (TAG-01, TAG-03): rename, folder or plain, colors. Merge
     and delete go to the trash and leave a rule that later imports follow;
     the rules are listed at the bottom and can be removed. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TagInfo, UpdateTag } from '../../lib/api/types';
  import { tagCounts } from '../../lib/library/filter';
  import { library } from '../../lib/library/library.svelte';
  import { t } from '../../lib/i18n/index.svelte';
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
      .filter((x) => x.name.toLowerCase().includes(q.trim().toLowerCase()))
      .sort((a, b) => Number(b.kind === 'folder') - Number(a.kind === 'folder') || a.name.localeCompare(b.name)),
  );

  async function change(tag: TagInfo, patch: Omit<UpdateTag, 'op_id' | 'base_rev'>) {
    try {
      await library.updateTag(tag, patch);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function rename(tag: TagInfo, name: string) {
    const v = name.trim();
    if (!v || v === tag.name) return;
    void change(tag, { name: v });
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

  const tagName = (id: number | null) => library.tags.find((x) => x.id === id)?.name ?? t('tags.page.removedTag');
  const pickedTags = $derived(library.tags.filter((x) => picked.has(x.id)));
  // Merge into the selected tag on the most characters unless one is chosen.
  const target = $derived(
    pickedTags.some((x) => x.id === into)
      ? into
      : ([...pickedTags].sort((a, b) => (counts.get(b.id) ?? 0) - (counts.get(a.id) ?? 0))[0]?.id ?? null),
  );

  function toggle(id: number, on: boolean) {
    const next = new Set(picked);
    if (on) next.add(id);
    else next.delete(id);
    picked = next;
  }

  async function merge() {
    if (target === null || pickedTags.length < 2) return;
    const from = pickedTags.filter((x) => x.id !== target);
    const names = from.map((x) => `"${x.name}"`).join(', ');
    if (!await askConfirm(t('tags.page.mergeConfirm', { names, into: tagName(target) }))) return;
    busy = true;
    try {
      const r = await http.post<{ links_added: number }>('/api/tags/merge', { op_id: newOpId(), from: from.map((x) => x.id), into: target });
      picked = new Set();
      into = null;
      await library.load();
      app.toast(t('tags.page.merged', { into: tagName(target), count: r.links_added }));
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function remove(tags: TagInfo[]) {
    if (!tags.length) return;
    const n = new Set(library.characters.filter((c) => c.tags.some((id) => tags.some((x) => x.id === id))).map((c) => c.id)).size;
    const one = tags.length === 1;
    const parts = [
      one ? t('tags.page.deleteOne', { name: tags[0]!.name }) : t('tags.page.deleteMany', { count: tags.length }),
      n ? (one ? t('tags.page.loseIt', { count: n }) : t('tags.page.loseThem', { count: n })) : '',
      one ? t('tags.page.laterOne') : t('tags.page.laterMany'),
    ];
    if (!await askConfirm(parts.filter(Boolean).join(' '))) return;
    busy = true;
    try {
      await http.post('/api/tags/delete', { op_id: newOpId(), ids: tags.map((x) => x.id) });
      for (const x of tags) library.forgetTag(x.id);
      picked = new Set([...picked].filter((id) => !tags.some((x) => x.id === id)));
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
    <input type="search" placeholder={t('tags.page.find')} bind:value={q} aria-label={t('tags.page.find')} />
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void create();
      }}
    >
      <input placeholder={t('tags.page.newName')} bind:value={newName} aria-label={t('tags.page.newName')} />
      <button type="submit" disabled={!newName.trim()}>{t('tags.page.add')}</button>
    </form>
  </div>

  <TagReview />

  {#if !library.loaded}
    <p class="muted">{t('tags.page.loading')}</p>
  {:else if library.tags.length === 0}
    <p class="muted">{t('tags.page.empty')}</p>
  {:else}
    <p class="muted small">
      {t('tags.page.summary', { count: library.tags.length })}
    </p>
    {#if pickedTags.length}
      <div class="bulk" role="region" aria-label={t('tags.page.selectedTags')}>
        <span class="small">{t('tags.page.selected', { count: pickedTags.length })}</span>
        {#if pickedTags.length > 1}
          <label class="small">
            {t('tags.page.mergeInto')}
            <Select
              value={String(target)}
              label={t('tags.page.keepTag')}
              options={pickedTags.map((x) => ({ value: String(x.id), label: `${x.name} (${counts.get(x.id) ?? 0})` }))}
              onchange={(v) => (into = Number(v))}
            />
          </label>
          <button onclick={merge} disabled={busy}>{t('tags.page.merge')}</button>
        {/if}
        <button onclick={() => remove(pickedTags)} disabled={busy}>{t('common.action.delete')}</button>
        <button class="link" onclick={() => (picked = new Set())}>{t('tags.page.clear')}</button>
      </div>
    {/if}
    <ul>
      {#each shown as tag (tag.id)}
        <li>
          <input type="checkbox" checked={picked.has(tag.id)} onchange={(e) => toggle(tag.id, e.currentTarget.checked)} aria-label={t('tags.page.select', { name: tag.name })} />
          <span class="swatch" style:background={tag.color ?? 'transparent'} aria-hidden="true"></span>
          {#if tag.review}<span class="new small" title={t('tags.page.isNewHint')}>{t('tags.page.isNew')}</span>{/if}
          <input class="name" value={tag.name} onchange={(e) => rename(tag, e.currentTarget.value)} aria-label={t('tags.page.nameOf', { name: tag.name })} />
          <span class="muted small count">{counts.get(tag.id) ?? 0}</span>
          <label class="small">
            <input type="checkbox" checked={tag.kind === 'folder'} onchange={(e) => change(tag, { folder: e.currentTarget.checked })} />
            {t('tags.page.folder')}
          </label>
          <input type="color" value={tag.color ?? '#888888'} onchange={(e) => change(tag, { color: e.currentTarget.value })} aria-label={t('tags.page.colorOf', { name: tag.name })} />
          {#if tag.color}<button class="link" onclick={() => change(tag, { color: null })}>{t('tags.page.noColor')}</button>{/if}
          <button class="icon" onclick={() => remove([tag])} aria-label={t('tags.page.deleteTag', { name: tag.name })}>✕</button>
        </li>
      {:else}
        <li class="muted">{t('tags.page.noMatch', { query: q })}</li>
      {/each}
    </ul>
  {/if}

  {#if library.loaded && library.tags.length > 1}<TagSuggestions />{/if}

  {#if rules?.length}
    <section class="rules">
      <h3>{t('tags.page.rules')}</h3>
      <p class="muted small">{t('tags.page.rulesAbout')}</p>
      <ul>
        {#each rules as r (r.id)}
          <li>
            <span class="name-ro">{r.name}</span>
            <span class="small muted">{r.action === 'merge' ? t('tags.page.filedUnder', { name: tagName(r.target_tag_id) }) : t('tags.page.leftOff')}</span>
            <span class="grow"></span>
            <button class="link" onclick={() => removeRule(r)}>{t('tags.page.removeRule')}</button>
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
  .small { font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .swatch { width: 12px; height: 12px; border-radius: 50%; border: 1px solid var(--border); flex: none; }
  .name { flex: 1; min-width: 140px; }
  .count { min-width: 3ch; text-align: right; }
  input[type='color'] { width: 32px; height: 24px; padding: 0; border: none; background: none; }
  .new { border: 1px solid var(--accent); color: var(--accent); border-radius: var(--radius-pill); padding: 0 6px; }
  .bulk { position: sticky; top: 0; z-index: 1; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 6px 8px; background: var(--bg); border: 1px solid var(--accent); border-radius: var(--radius); }
  .rules { display: grid; gap: 6px; margin-top: 12px; }
  .rules h3 { margin: 0; font-size: var(--text-lg); }
  .name-ro { min-width: 140px; }
  .grow { flex: 1; }
  .link { background: none; border: none; color: var(--accent); font-size: var(--text-sm); cursor: pointer; padding: 0 4px; }
</style>
