<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Cards that name no source (LIB-12): search Chub for each by name and
     confirm a match to link it. Each search makes up to five paced requests,
     so cards are searched one at a time, never in parallel. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import VirtualList from '../ui/VirtualList.svelte';

  interface Match {
    url: string;
    remote_id: string;
    name: string;
    creator: string | null;
    tagline: string | null;
    avatar_url: string | null;
    stars: number | null;
    score: number;
    likely: boolean;
    verified: boolean;
  }
  interface Found {
    matches: Match[];
    searched: number;
    compared: number;
  }
  type State = { kind: 'searching' } | { kind: 'done'; found: Found } | { kind: 'error'; text: string };

  let { ids, active = true, onlinked }: { ids: number[]; active?: boolean; onlinked: (id: number) => void } = $props();

  let results = $state<Record<number, State>>({});
  let linking = $state<number | null>(null);
  let running = $state(false);
  let stopAsked = false;
  let q = $state('');

  const rows = $derived(
    ids.map((id) => {
      const c = library.byId(id);
      return { id, name: c?.name ?? `Character ${id}`, creator: c?.creator ?? null, image: c?.image ?? null };
    }),
  );
  const shown = $derived(rows.filter((r) => !q.trim() || r.name.toLowerCase().includes(q.trim().toLowerCase())));
  const left = $derived(rows.filter((r) => !results[r.id] || results[r.id]!.kind === 'error').length);
  const found = $derived(rows.filter((r) => { const s = results[r.id]; return s?.kind === 'done' && s.found.matches.length > 0; }).length);

  async function search(id: number) {
    results = { ...results, [id]: { kind: 'searching' } };
    try {
      const f = await http.get<Found>(`/api/characters/${id}/source-matches`);
      results = { ...results, [id]: { kind: 'done', found: f } };
    } catch (e) {
      results = { ...results, [id]: { kind: 'error', text: errText(e) } };
    }
  }

  async function searchAll() {
    running = true;
    stopAsked = false;
    try {
      for (const r of rows) {
        if (stopAsked || !active) break;
        const s = results[r.id];
        if (s && s.kind !== 'error') continue;
        await search(r.id);
      }
    } finally {
      running = false;
    }
  }

  async function link(id: number, m: Match) {
    linking = id;
    try {
      const r = await http.post<{ linked: number; skipped: number }>('/api/sources/link', {
        op_id: newOpId(),
        links: [{ character_id: id, url: m.url }],
      });
      app.toast(r.linked ? `Linked to ${m.name} on Chub.` : 'This card already has a source.');
      onlinked(id);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      linking = null;
    }
  }

  const pct = (s: number) => `${Math.round(Math.min(1, Math.max(0, s)) * 100)}%`;
</script>

<div class="head">
  <p class="muted small">
    These cards carry no source id. RustyTavern can search Chub for each by name, read the closest results and compare their text with yours. Nothing is downloaded into your library and
    nothing is linked until you pick a match. Only Chub is searched: Botbooru does not allow automated searches and RisuRealm has no public search.
  </p>
  {#if ids.length === 0}
    <p class="muted">Every card without a source id has been linked or there are none.</p>
  {:else}
    <div class="row">
      <input type="search" placeholder="Find a card" bind:value={q} aria-label="Find a card" />
      {#if running}
        <button onclick={() => (stopAsked = true)}>Stop after this card</button>
      {:else}
        <button class="primary" disabled={left === 0} onclick={searchAll}>
          {left === rows.length ? 'Search Chub for each card' : `Search the ${left.toLocaleString()} left`}
        </button>
      {/if}
    </div>
    <p class="small muted">
      {ids.length.toLocaleString()} {ids.length === 1 ? 'card' : 'cards'} without a source id{#if found}, {found.toLocaleString()} with possible matches{/if}. Searches run one card at a time and take a few seconds each.
    </p>
  {/if}
</div>

{#if ids.length}
  <div class="list">
    <VirtualList items={shown} key={(r) => r.id} estimate={56} overscan={400} {active} bottom={false}>
      {#snippet row(r)}{@render card(r, results[r.id])}{/snippet}
    </VirtualList>
  </div>
{/if}

{#snippet card(r: (typeof rows)[number], s: State | undefined)}
        <div class="item">
          <div class="me">
            {#if avatarUrl(r.image)}<img src={avatarUrl(r.image)} alt="" width="32" height="32" loading="lazy" />{:else}<span class="ph"></span>{/if}
            <span class="name">{r.name}{#if r.creator}{" "}<span class="muted small">by {r.creator}</span>{/if}</span>
            {#if !s || s.kind === 'error'}
              <button disabled={running} onclick={() => search(r.id)}>{s ? 'Try again' : 'Find on Chub'}</button>
            {:else if s.kind === 'searching'}
              <span class="small muted" role="status"><span class="spin" aria-hidden="true"></span>Searching Chub…</span>
            {/if}
          </div>
          {#if s?.kind === 'error'}
            <p class="error small">{s.text}</p>
          {:else if s?.kind === 'done'}
            {#if s.found.matches.length === 0}
              <p class="small muted">
                No match on Chub ({s.found.searched.toLocaleString()} {s.found.searched === 1 ? 'result' : 'results'} looked at, {s.found.compared.toLocaleString()} read and compared). It may not be on Chub, or its title there may differ.
              </p>
            {:else}
              <ul class="matches">
                {#each s.found.matches as m (m.url)}
                  <li>
                    <div class="minfo">
                      <a href={m.url} target="_blank" rel="noopener noreferrer">{m.name}</a>
                      {#if m.creator}{" "}<span class="small muted">by {m.creator}</span>{/if}
                      <div class="badges small">
                        <span class="badge" title="How closely the name, creator and notes match">{pct(m.score)}</span>
                        {#if m.verified}<span class="badge good" title="The card text at Chub matches yours">Same text</span>
                        {:else if m.likely}<span class="badge good">Likely</span>{/if}
                        {#if m.stars}<span class="muted">★ {m.stars.toLocaleString()}</span>{/if}
                      </div>
                      {#if m.tagline}<div class="small muted tagline">{m.tagline}</div>{/if}
                    </div>
                    <button class={{ primary: m.likely || m.verified }} disabled={linking !== null} onclick={() => link(r.id, m)}>
                      {linking === r.id ? 'Linking…' : 'Link'}
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
          {/if}
        </div>
{/snippet}

<style>
  .head { padding: 12px; display: grid; gap: 8px; flex: none; max-width: 900px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row input[type='search'] { flex: 1; min-width: 160px; }
  .small { font-size: 12px; }
  .list { flex: 1; min-height: 0; }
  .item { padding: 8px 12px; border-bottom: 1px solid var(--border); display: grid; gap: 6px; }
  .me { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  .me img, .ph { width: 32px; height: 32px; border-radius: 6px; object-fit: cover; flex: none; background: var(--border); }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .matches { list-style: none; margin: 0 0 0 40px; padding: 0; display: grid; gap: 6px; }
  .matches li { display: flex; gap: 8px; align-items: center; border: 1px solid var(--border); border-radius: 8px; padding: 6px 8px; }
  .minfo { flex: 1; min-width: 0; }
  .tagline { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .badges { display: flex; gap: 6px; align-items: center; margin-top: 2px; }
  .badge { padding: 0 6px; border-radius: 999px; border: 1px solid var(--border); }
  .badge.good { border-color: var(--accent); }
  .primary { background: var(--accent); color: var(--bg); border: none; }
  .spin { display: inline-block; width: 10px; height: 10px; margin-right: 6px; border: 2px solid var(--border); border-top-color: var(--accent); border-radius: 50%; animation: spin 0.8s linear infinite; vertical-align: -1px; }
  @keyframes spin { to { transform: rotate(360deg); } }
  @media (max-width: 600px) { .matches { margin-left: 0; } }
</style>
