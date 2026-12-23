<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- "Link your library": cards imported before sources existed often carry
     their Chub or Botbooru id. Review what was found, untick any you do not
     want, and link them all in one request. Nothing is downloaded. Cards
     that name no source get searched for by name on the second view. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';
  import VirtualList from '../ui/VirtualList.svelte';
  import SourceMatches from './SourceMatches.svelte';

  interface Candidate {
    kind: string;
    remote_id: string;
    url: string;
  }
  interface Suggestion {
    character_id: number;
    name: string;
    candidates: Candidate[];
  }

  let { active = true }: { active?: boolean } = $props();

  const SITES = { chub: 'tags.sites.chub', botbooru: 'tags.sites.botbooru', risu: 'tags.sites.risu', url: 'tags.sites.url' } as const;
  const site = (k: string) => (k in SITES ? t(SITES[k as keyof typeof SITES]) : k);
  // Chub and RisuRealm can be watched; Botbooru only on request, so prefer the others.
  const ORDER = ['chub', 'risu', 'url', 'botbooru'];

  let items = $state<Suggestion[] | null>(null);
  let withoutIds = $state<number[]>([]);
  let view = $state<'ids' | 'search'>('ids');
  const without = $derived(withoutIds.length);
  let off = $state<Set<number>>(new Set());
  let pick = $state<Record<number, number>>({});
  let q = $state('');
  let busy = $state(false);
  let error = $state('');

  async function load() {
    error = '';
    try {
      const r = await http.get<{ suggestions: Suggestion[]; without: number; without_ids: number[] }>('/api/sources/suggest');
      // Names and avatars for the cards without ids come from the index.
      await library.ensure();
      for (const s of r.suggestions) s.candidates.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
      items = r.suggestions;
      withoutIds = r.without_ids;
      if (r.suggestions.length === 0 && r.without_ids.length > 0) view = 'search';
      off = new Set();
      pick = {};
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(load);

  const chosen = (s: Suggestion): Candidate => s.candidates[pick[s.character_id] ?? 0]!;
  const shown = $derived((items ?? []).filter((s) => !q.trim() || s.name.toLowerCase().includes(q.trim().toLowerCase())));
  const selected = $derived((items ?? []).filter((s) => !off.has(s.character_id)));
  const byKind = $derived(
    selected.reduce<Record<string, number>>((m, s) => {
      const k = chosen(s).kind;
      m[k] = (m[k] ?? 0) + 1;
      return m;
    }, {}),
  );

  function toggle(id: number, on: boolean) {
    const next = new Set(off);
    if (on) next.delete(id);
    else next.add(id);
    off = next;
  }

  function setShown(on: boolean) {
    const next = new Set(off);
    for (const s of shown) {
      if (on) next.delete(s.character_id);
      else next.add(s.character_id);
    }
    off = next;
  }

  async function linkAll() {
    if (!selected.length) return;
    busy = true;
    try {
      const links = selected.map((s) => ({ character_id: s.character_id, url: chosen(s).url }));
      const r = await http.post<{ linked: number; skipped: number }>('/api/sources/link', { op_id: newOpId(), links });
      app.toast(r.skipped ? t('tags.link.linkedSkipped', { count: r.linked, skipped: r.skipped }) : t('tags.link.linked', { count: r.linked }));
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }
</script>

<div class="link-page">
  {#if items && withoutIds.length}
    <div class="views" role="group" aria-label={t('tags.link.which')}>
      <button aria-pressed={view === 'ids'} onclick={() => (view = 'ids')}>{t('tags.link.withIds', { count: items.length })}</button>
      <button aria-pressed={view === 'search'} onclick={() => (view = 'search')}>{t('tags.link.withoutIds', { count: withoutIds.length })}</button>
    </div>
  {/if}
  {#if view === 'search'}
    <SourceMatches ids={withoutIds} {active} onlinked={(id) => (withoutIds = withoutIds.filter((x) => x !== id))} />
  {:else}
  <div class="head">
    <p class="muted small">
      {t('tags.link.about')}
    </p>
    {#if error}
      <p class="error">{error} <button class="icon" onclick={load}>{t('tags.retry')}</button></p>
    {:else if !items}
      <p class="muted">{t('tags.link.looking')}</p>
    {:else if items.length === 0}
      <p class="muted">{without ? t('tags.link.nothingWithout', { count: without }) : t('tags.link.nothing')}</p>
    {:else}
      <div class="row">
        <input type="search" placeholder={t('tags.findCard')} bind:value={q} aria-label={t('tags.findCard')} />
        <button onclick={() => setShown(true)}>{q.trim() ? t('tags.link.selectShown') : t('tags.link.selectAll')}</button>
        <button onclick={() => setShown(false)}>{q.trim() ? t('tags.link.selectNoneShown') : t('tags.link.selectNone')}</button>
      </div>
      <div class="row">
        <span class="small">
          {t('tags.link.selectedOf', { selected: selected.length, total: items.length })}
          {#each Object.entries(byKind) as [k, n] (k)}<span class="kind {k}">{site(k)} {fmt.number(n)}</span>{/each}
          {#if without}<span class="muted">{t('tags.link.noId', { count: without })}</span>{/if}
        </span>
        <span class="grow"></span>
        <button class="primary" disabled={busy || !selected.length} onclick={linkAll}>
          {busy ? t('tags.linking') : t('tags.link.linkCount', { count: selected.length })}
        </button>
      </div>
    {/if}
  </div>

  {#if items?.length}
    <div class="list">
      <VirtualList items={shown} key={(s) => s.character_id} estimate={44} overscan={400} {active} bottom={false}>
        {#snippet row(s)}
          <div class="item">
            <input type="checkbox" checked={!off.has(s.character_id)} onchange={(e) => toggle(s.character_id, e.currentTarget.checked)} aria-label={t('tags.link.linkOne', { name: s.name })} />
            <span class="name">{s.name}</span>
            {#if s.candidates.length > 1}
              <Select
                value={String(pick[s.character_id] ?? 0)}
                label={t('tags.link.sourceFor', { name: s.name })}
                options={s.candidates.map((c, i) => ({ value: String(i), label: site(c.kind) }))}
                onchange={(v) => (pick = { ...pick, [s.character_id]: Number(v) })}
              />
            {:else}
              <span class="kind {chosen(s).kind}">{site(chosen(s).kind)}</span>
            {/if}
            <a href={chosen(s).url} target="_blank" rel="noopener noreferrer" class="small">{chosen(s).remote_id}</a>
          </div>
        {/snippet}
      </VirtualList>
    </div>
  {/if}
  {/if}
</div>

<style>
  .link-page { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  .views { display: flex; gap: 4px; padding: 12px 12px 0; flex: none; flex-wrap: wrap; }
  .views button[aria-pressed='true'] { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 18%, transparent); }
  .head { padding: 12px; display: grid; gap: 8px; flex: none; max-width: 900px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row input[type='search'] { flex: 1; min-width: 160px; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  .list { flex: 1; min-height: 0; }
  .item { display: flex; gap: 8px; align-items: center; padding: 6px 12px; border-bottom: 1px solid var(--border); min-height: 32px; }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .item a { max-width: 30%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--muted); }
  .kind { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-pill); border: 1px solid var(--border); margin-left: 6px; }
  .kind.chub { border-color: var(--accent); }
  .kind.botbooru { opacity: 0.8; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
