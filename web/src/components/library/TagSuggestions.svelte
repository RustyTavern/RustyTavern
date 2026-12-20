<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Tag merge suggestions (TAG-02): plurals and look-alikes from the
     built-in embedder. Each member is accepted or turned down on its own,
     because the small model sometimes pairs opposites. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';

  interface Member {
    id: number;
    name: string;
    count: number;
    score: number;
    reason: 'plural' | 'similar' | string;
  }
  interface Group {
    into: number;
    name: string;
    count: number;
    members: Member[];
  }

  let threshold = $state(0.85);
  let groups = $state<Group[] | null>(null);
  let embedError = $state<string | null>(null);
  let loading = $state(false);
  let firstRun = $state(true);
  let error = $state('');
  let busy = $state<Set<number>>(new Set());

  async function find() {
    loading = true;
    error = '';
    try {
      const t = Math.min(1, Math.max(0.5, threshold));
      const r = await http.get<{ groups: Group[]; embed_error: string | null }>(
        `/api/tags/suggestions?threshold=${t}&embeddings=true`,
      );
      groups = r.groups;
      embedError = r.embed_error;
      firstRun = false;
    } catch (e) {
      error = errText(e);
    } finally {
      loading = false;
    }
  }

  function drop(g: Group, m: Member) {
    if (!groups) return;
    g.members = g.members.filter((x) => x.id !== m.id);
    groups = groups.filter((x) => x.members.length > 0);
  }

  async function run(m: Member, f: () => Promise<unknown>) {
    busy = new Set(busy).add(m.id);
    try {
      await f();
      return true;
    } catch (e) {
      app.toast(errText(e), 'error');
      return false;
    } finally {
      const next = new Set(busy);
      next.delete(m.id);
      busy = next;
    }
  }

  async function accept(g: Group, m: Member) {
    const ok = await run(m, () => http.post('/api/tags/merge', { op_id: newOpId(), from: [m.id], into: g.into }));
    if (!ok) return;
    drop(g, m);
    await library.load().catch(() => undefined);
  }

  async function reject(g: Group, m: Member) {
    if (await run(m, () => http.post('/api/tags/suggestions/reject', { op_id: newOpId(), a: g.into, b: m.id }))) drop(g, m);
  }

  const total = $derived((groups ?? []).reduce((n, g) => n + g.members.length, 0));
</script>

<section class="suggest">
  <div class="row">
    <h3>Similar tags</h3>
    <label class="small">
      Match at least
      <input type="number" min="0.5" max="1" step="0.01" bind:value={threshold} aria-label="Similarity threshold" />
    </label>
    <button onclick={find} disabled={loading}>{groups ? 'Look again' : 'Find similar tags'}</button>
  </div>
  <p class="muted small">
    Finds plurals and tags that mean the same thing. Lower numbers find more, with more wrong guesses. Merging works like the Merge button above and saves an import rule; "Different" stops that pair from being suggested again.
  </p>

  {#if loading}
    <p class="muted small" role="status">
      <span class="spinner" aria-hidden="true"></span>
      {firstRun ? 'Looking… The first time downloads the matching model (about 130 MB), which can take a few minutes.' : 'Looking…'}
    </p>
  {:else if error}
    <p class="error small">{error}</p>
  {/if}
  {#if embedError}<p class="warn small">{embedError}</p>{/if}

  {#if groups && !loading}
    {#if groups.length === 0}
      <p class="muted small">No suggestions at {threshold}. Try a lower number.</p>
    {:else}
      <p class="muted small">{total} {total === 1 ? 'suggestion' : 'suggestions'}.</p>
      <ul class="groups">
        {#each groups as g (g.into)}
          <li>
            <div class="into">Keep <b>{g.name}</b> <span class="muted small">({g.count})</span></div>
            <ul>
              {#each g.members as m (m.id)}
                <li class="member">
                  <span>{m.name} <span class="muted small">({m.count})</span></span>
                  <span class="small muted">{m.reason === 'plural' ? 'plural' : `${Math.round(m.score * 100)}% alike`}</span>
                  <span class="grow"></span>
                  <button disabled={busy.has(m.id)} onclick={() => accept(g, m)} title="Move its characters to {g.name}">Merge</button>
                  <button disabled={busy.has(m.id)} onclick={() => reject(g, m)} title="Not the same; do not suggest again">Different</button>
                </li>
              {/each}
            </ul>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
</section>

<style>
  .suggest { display: grid; gap: 6px; margin-top: 12px; }
  h3 { margin: 0; font-size: 14px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row h3 { margin-right: auto; }
  .row input { width: 5em; }
  .small { font-size: 12px; margin: 0; }
  .warn { color: var(--warning, var(--danger)); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  .groups > li { border: 1px solid var(--border); border-radius: var(--radius); padding: 6px 8px; display: grid; gap: 4px; }
  .member { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding-left: 12px; }
  .grow { flex: 1; }
  .spinner { display: inline-block; width: 10px; height: 10px; border: 2px solid var(--border); border-top-color: var(--accent); border-radius: 50%; animation: spin 0.8s linear infinite; vertical-align: -1px; margin-right: 4px; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
