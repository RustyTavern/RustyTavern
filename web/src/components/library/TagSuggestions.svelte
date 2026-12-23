<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Tag merge suggestions (TAG-02): plurals, spelling variants and, on request,
     meaning matches from the built-in embedder. Each member is accepted or turned down on its own,
     because the small model sometimes pairs opposites. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';
  import { around, t } from '../../lib/i18n/index.svelte';

  interface Member {
    id: number;
    name: string;
    count: number;
    score: number;
    reason: 'plural' | 'spelling' | 'typo' | 'similar' | string;
  }
  interface Group {
    into: number;
    name: string;
    count: number;
    members: Member[];
  }

  let threshold = $state(0.9);
  let byMeaning = $state(false);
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
      const th = Math.min(1, Math.max(0.5, threshold));
      // Spelling variants need no model; meaning matches download and run it.
      const r = await http.get<{ groups: Group[]; embed_error: string | null }>(
        `/api/tags/suggestions?threshold=${th}&embeddings=${byMeaning}`,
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

  function why(m: Member): string {
    if (m.reason === 'plural') return t('tags.suggest.plural');
    if (m.reason === 'spelling') return t('tags.suggest.spelling');
    if (m.reason === 'typo') return t('tags.suggest.typo');
    return t('tags.suggest.alike', { percent: Math.round(m.score * 100) });
  }

  const keepText = $derived(around('tags.suggest.keep', 'name', { name: '' }));
  const total = $derived((groups ?? []).reduce((n, g) => n + g.members.length, 0));
</script>

<section class="suggest">
  <div class="row">
    <h3>{t('tags.suggest.title')}</h3>
    <label class="small">
      <input type="checkbox" bind:checked={byMeaning} />
      {t('tags.suggest.byMeaning')}
    </label>
    {#if byMeaning}
      <label class="small">
        {t('tags.suggest.threshold')}
        <input type="number" min="0.5" max="1" step="0.01" bind:value={threshold} aria-label={t('tags.suggest.thresholdLabel')} />
      </label>
    {/if}
    <button onclick={find} disabled={loading}>{groups ? t('tags.suggest.again') : t('tags.suggest.find')}</button>
  </div>
  <p class="muted small">
    {t('tags.suggest.about')}
  </p>

  {#if loading}
    <p class="muted small" role="status">
      <span class="spinner" aria-hidden="true"></span>
      {firstRun ? t('tags.suggest.firstRun') : t('tags.looking')}
    </p>
  {:else if error}
    <p class="error small">{error}</p>
  {/if}
  {#if embedError}<p class="warn small">{embedError}</p>{/if}

  {#if groups && !loading}
    {#if groups.length === 0}
      <p class="muted small">{byMeaning ? t('tags.suggest.none', { threshold }) : t('tags.suggest.noneSpelling')}</p>
    {:else}
      <p class="muted small">{t('tags.suggest.count', { count: total })}</p>
      <ul class="groups">
        {#each groups as g (g.into)}
          <li>
            <div class="into">{keepText[0]}<b>{g.name}</b>{keepText[1]} <span class="muted small">({g.count})</span></div>
            <ul>
              {#each g.members as m (m.id)}
                <li class="member">
                  <span>{m.name} <span class="muted small">({m.count})</span></span>
                  <span class="small muted">{why(m)}</span>
                  <span class="grow"></span>
                  <button disabled={busy.has(m.id)} onclick={() => accept(g, m)} title={t('tags.suggest.mergeHint', { name: g.name })}>{t('tags.suggest.merge')}</button>
                  <button disabled={busy.has(m.id)} onclick={() => reject(g, m)} title={t('tags.suggest.differentHint')}>{t('tags.suggest.different')}</button>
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
  h3 { margin: 0; font-size: var(--text-lg); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row h3 { margin-right: auto; }
  .row input { width: 5em; }
  .small { font-size: var(--text-sm); margin: 0; }
  .warn { color: var(--danger); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  .groups > li { border: 1px solid var(--border); border-radius: var(--radius); padding: 6px 8px; display: grid; gap: 4px; }
  .member { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding-left: 12px; }
  .grow { flex: 1; }
  .spinner { display: inline-block; width: 10px; height: 10px; border: 2px solid var(--border); border-top-color: var(--accent); border-radius: 50%; animation: spin 0.8s linear infinite; vertical-align: -1px; margin-right: 4px; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
