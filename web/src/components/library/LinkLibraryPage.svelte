<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- "Link your library": cards imported before sources existed often carry
     their Chub or Botbooru id. Review what was found, untick any you do not
     want, and link them all in one request. Nothing is downloaded. Cards
     that name no source get searched for by name on the second view. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';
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

  const SITES: Record<string, string> = { chub: 'Chub', botbooru: 'Botbooru', risu: 'RisuRealm', url: 'Link' };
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
      app.toast(`Linked ${r.linked.toLocaleString()} ${r.linked === 1 ? 'card' : 'cards'}${r.skipped ? `; ${r.skipped} already had a source` : ''}.`);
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
    <div class="views" role="group" aria-label="Which cards">
      <button aria-pressed={view === 'ids'} onclick={() => (view = 'ids')}>With a source id ({items.length.toLocaleString()})</button>
      <button aria-pressed={view === 'search'} onclick={() => (view = 'search')}>Without one ({withoutIds.length.toLocaleString()})</button>
    </div>
  {/if}
  {#if view === 'search'}
    <SourceMatches ids={withoutIds} {active} onlinked={(id) => (withoutIds = withoutIds.filter((x) => x !== id))} />
  {:else}
  <div class="head">
    <p class="muted small">
      These cards carry the id of the site they came from. Linking lets RustyTavern check them for updates and spot cards you already have. Nothing is downloaded now.
      Cards linked to Botbooru are never checked automatically; use Check for updates on one when you want to know.
    </p>
    {#if error}
      <p class="error">{error} <button class="icon" onclick={load}>Retry</button></p>
    {:else if !items}
      <p class="muted">Looking through your cards…</p>
    {:else if items.length === 0}
      <p class="muted">Nothing to link: every card with a source id is linked already{without ? `, and ${without} cards carry none` : ''}.</p>
    {:else}
      <div class="row">
        <input type="search" placeholder="Find a card" bind:value={q} aria-label="Find a card" />
        <button onclick={() => setShown(true)}>Select {q.trim() ? 'shown' : 'all'}</button>
        <button onclick={() => setShown(false)}>Select none{q.trim() ? ' shown' : ''}</button>
      </div>
      <div class="row">
        <span class="small">
          {selected.length.toLocaleString()} of {items.length.toLocaleString()} selected
          {#each Object.entries(byKind) as [k, n] (k)}<span class="kind {k}">{SITES[k] ?? k} {n.toLocaleString()}</span>{/each}
          {#if without}<span class="muted">· {without} cards have no source id</span>{/if}
        </span>
        <span class="grow"></span>
        <button class="primary" disabled={busy || !selected.length} onclick={linkAll}>
          {busy ? 'Linking…' : `Link ${selected.length.toLocaleString()} ${selected.length === 1 ? 'card' : 'cards'}`}
        </button>
      </div>
    {/if}
  </div>

  {#if items?.length}
    <div class="list">
      <VirtualList items={shown} key={(s) => s.character_id} estimate={44} overscan={400} {active} bottom={false}>
        {#snippet row(s)}
          <div class="item">
            <input type="checkbox" checked={!off.has(s.character_id)} onchange={(e) => toggle(s.character_id, e.currentTarget.checked)} aria-label="Link {s.name}" />
            <span class="name">{s.name}</span>
            {#if s.candidates.length > 1}
              <select
                value={String(pick[s.character_id] ?? 0)}
                onchange={(e) => (pick = { ...pick, [s.character_id]: Number(e.currentTarget.value) })}
                aria-label="Source for {s.name}"
              >
                {#each s.candidates as c, i (c.url)}<option value={String(i)}>{SITES[c.kind] ?? c.kind}</option>{/each}
              </select>
            {:else}
              <span class="kind {chosen(s).kind}">{SITES[chosen(s).kind] ?? chosen(s).kind}</span>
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
  .small { font-size: 12px; }
  .list { flex: 1; min-height: 0; }
  .item { display: flex; gap: 8px; align-items: center; padding: 6px 12px; border-bottom: 1px solid var(--border); min-height: 32px; }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .item a { max-width: 30%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--muted); }
  .kind { font-size: 11px; padding: 1px 6px; border-radius: 999px; border: 1px solid var(--border); margin-left: 6px; }
  .kind.chub { border-color: var(--accent); }
  .kind.botbooru { opacity: 0.8; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
