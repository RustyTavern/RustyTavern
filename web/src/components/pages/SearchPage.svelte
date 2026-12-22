<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Search every chat, one chat or one character's chats (CHAT-12), by words
     or by meaning. A result opens its chat at the message. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, qs } from '../../lib/api/http';
  import { search } from '../../lib/chat/search.svelte';
  import { highlightTerms, marks } from '../../lib/chat/searchText';
  import { around, fmt, t } from '../../lib/i18n/index.svelte';

  interface Hit {
    chat_id: number;
    chat_title: string;
    message_id: number;
    swipe_index: number;
    active: boolean;
    author_kind: string;
    author_name: string;
    created_at: number;
    snippet: string;
    score?: number;
  }
  interface Status {
    meaning: boolean;
    indexed: number;
    total: number;
  }

  let { active = true }: { active?: boolean } = $props();

  let q = $state('');
  let mode = $state<'words' | 'meaning'>('words');
  let results = $state<Hit[] | null>(null);
  let next = $state<number | null>(null);
  let busy = $state(false);
  let error = $state('');
  let asked = $state('');
  let status = $state<Status | null>(null);
  let box: HTMLInputElement | undefined = $state();

  const terms = $derived(highlightTerms(asked));
  const meaningOn = $derived(app.userSettings['search.meaning']?.value === true);
  const pct = $derived(status && status.total ? Math.floor((status.indexed / status.total) * 100) : 100);

  // A scope set from a chat or character focuses the box for typing.
  $effect(() => {
    void search.asked;
    results = null;
    asked = '';
    box?.focus();
  });

  async function loadStatus() {
    try {
      status = await http.get<Status>('/api/search/status');
    } catch {
      // The toggle still works; the progress just stays hidden.
    }
  }

  // While the index is being built, show it filling up.
  $effect(() => {
    if (!active) return;
    void meaningOn;
    void loadStatus();
    const timer = setInterval(() => {
      if (meaningOn && status && status.indexed < status.total) void loadStatus();
    }, 3000);
    return () => clearInterval(timer);
  });

  function params(offset: number) {
    const s = search.scope;
    return qs({
      q: q.trim(),
      mode: mode === 'meaning' ? 'meaning' : undefined,
      chat_id: s?.kind === 'chat' ? s.id : undefined,
      character_id: s?.kind === 'character' ? s.id : undefined,
      limit: 30,
      offset: offset || undefined,
    });
  }

  async function run(more = false) {
    if (!q.trim()) return;
    busy = true;
    error = '';
    try {
      const r = await http.get<{ results: Hit[]; next_offset: number | null }>('/api/search/messages' + params(more ? (next ?? 0) : 0));
      results = more && results ? [...results, ...r.results] : r.results;
      next = r.next_offset;
      asked = q.trim();
    } catch (e) {
      error = errText(e);
      if (!more) results = null;
    } finally {
      busy = false;
    }
  }

  async function setMeaning(on: boolean) {
    await app.setUserSetting('search.meaning', on);
    await loadStatus();
    if (!on && mode === 'meaning') mode = 'words';
  }

  const helpText = $derived(around('search.help', 'example', { example: '' }));

  function when(secs: number): string {
    return fmt.dateTime(secs * 1000);
  }
</script>

<div class="search">
  <form class="row" onsubmit={(e) => (e.preventDefault(), run())}>
    <input
      bind:this={box}
      type="search"
      bind:value={q}
      placeholder={mode === 'meaning' ? t('search.placeholderMeaning') : t('search.placeholderWords')}
      aria-label={t('search.label')}
    />
    <button class="primary" type="submit" disabled={busy || !q.trim()}>{busy ? t('search.searching') : t('search.submit')}</button>
  </form>

  <div class="row small">
    {#if search.scope}
      <span class="chip">
        {search.scope.kind === 'chat' ? t('search.inChat', { title: search.scope.title }) : t('search.inCharacter', { name: search.scope.name })}
        <button class="icon" aria-label={t('search.clearScope')} onclick={() => ((search.scope = null), q.trim() && run())}>×</button>
      </span>
    {:else}
      <span class="muted">{t('search.allChats')}</span>
    {/if}
    <span class="grow"></span>
    <div class="modes" role="group" aria-label={t('search.by')}>
      <button type="button" aria-pressed={mode === 'words'} onclick={() => ((mode = 'words'), asked && run())}>{t('search.words')}</button>
      <button type="button" aria-pressed={mode === 'meaning'} disabled={!meaningOn} title={meaningOn ? '' : t('search.meaningOffHint')} onclick={() => ((mode = 'meaning'), asked && run())}>{t('search.meaning')}</button>
    </div>
  </div>

  {#if error}<p class="error">{error}</p>{/if}

  {#if results}
    {#if results.length === 0}
      <p class="muted">{search.scope ? t('search.nothingHere') : t('search.nothing')}{#if mode === 'meaning' && status && status.indexed < status.total} {t('search.stillPreparing', { pct })}{/if}</p>
    {:else}
      <ul class="results">
        {#each results as h (`${h.message_id}:${h.swipe_index}`)}
          <li>
            <button class="hit" onclick={() => search.jump(h.chat_id, h.message_id)}>
              <span class="meta small">
                <strong>{h.chat_title || t('search.chatN', { id: h.chat_id })}</strong>
                <span class="muted">· {h.author_name} · {when(h.created_at)}</span>
                {#if !h.active}<span class="badge" title={t('terms.swipe.searchBadgeHint')}>{t('terms.swipe.searchBadge')}</span>{/if}
                {#if h.score !== undefined}<span class="badge" title={t('search.scoreHint')}>{Math.round(h.score * 100)}%</span>{/if}
              </span>
              <span class="snippet">{#each marks(h.snippet, terms) as p, i (i)}{#if p.hit}<mark>{p.text}</mark>{:else}{p.text}{/if}{/each}</span>
            </button>
          </li>
        {/each}
      </ul>
      {#if next !== null}<button class="more" disabled={busy} onclick={() => run(true)}>{busy ? t('common.state.loading') : t('search.more')}</button>{/if}
    {/if}
  {:else if !error}
    <p class="muted small">{helpText[0]}<em>{t('search.helpExample')}</em>{helpText[1]} {t('terms.swipe.allSearched')}</p>
  {/if}

  <section class="meaning">
    <label class="opt">
      <input type="checkbox" checked={meaningOn} onchange={(e) => setMeaning(e.currentTarget.checked)} />
      {t('search.meaningToggle')}
    </label>
    <p class="muted small">{t('search.meaningAbout')}</p>
    {#if meaningOn && status}
      {#if status.indexed < status.total}
        <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={status.total} aria-valuenow={status.indexed} aria-label={t('search.preparedLabel')}>
          <span style:width="{pct}%"></span>
        </div>
        <p class="small muted">{t('search.prepared', { indexed: status.indexed, total: status.total })}</p>
      {:else}
        <p class="small muted">{t('search.ready', { total: status.total })}</p>
      {/if}
    {/if}
  </section>
</div>

<style>
  .search { padding: 12px; display: grid; gap: 10px; max-width: 900px; padding-bottom: calc(16px + var(--kb, 0px)); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 160px; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  .chip { display: inline-flex; align-items: center; gap: 4px; padding: 0 0 0 8px; border: 1px solid var(--accent); border-radius: var(--radius-pill); }
  .modes { display: flex; gap: 2px; }
  .modes button[aria-pressed='true'] { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 18%, transparent); }
  .results { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .hit { width: 100%; text-align: left; display: grid; gap: 4px; padding: 8px 10px; border: 1px solid var(--border); border-radius: var(--radius-md); background: var(--bg-2); }
  .hit:hover { border-color: var(--accent); }
  .meta { display: flex; gap: 6px; align-items: baseline; flex-wrap: wrap; }
  .snippet { white-space: pre-wrap; overflow-wrap: anywhere; }
  mark { background: color-mix(in srgb, var(--accent) 35%, transparent); color: inherit; border-radius: var(--radius-xs); }
  .badge { padding: 0 6px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .more { justify-self: start; }
  .meaning { display: grid; gap: 4px; border-top: 1px solid var(--border); padding-top: 10px; }
  .opt { display: flex; gap: 8px; align-items: center; }
  .bar { height: 6px; border-radius: var(--radius-xs); background: var(--border); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--accent); }
  p { margin: 0; }
</style>
