<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Search every chat, one chat or one character's chats (CHAT-12), by words
     or by meaning. A result opens its chat at the message. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, qs } from '../../lib/api/http';
  import { search } from '../../lib/chat/search.svelte';
  import { highlightTerms, marks } from '../../lib/chat/searchText';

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
    const t = setInterval(() => {
      if (meaningOn && status && status.indexed < status.total) void loadStatus();
    }, 3000);
    return () => clearInterval(t);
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

  function when(secs: number): string {
    return new Date(secs * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
  }
</script>

<div class="search">
  <form class="row" onsubmit={(e) => (e.preventDefault(), run())}>
    <input
      bind:this={box}
      type="search"
      bind:value={q}
      placeholder={mode === 'meaning' ? 'Describe what happened' : 'Words, "a phrase", -leave out'}
      aria-label="Search messages"
    />
    <button class="primary" type="submit" disabled={busy || !q.trim()}>{busy ? 'Searching…' : 'Search'}</button>
  </form>

  <div class="row small">
    {#if search.scope}
      <span class="chip">
        In {search.scope.kind === 'chat' ? `this chat: ${search.scope.title}` : `chats with ${search.scope.name}`}
        <button class="icon" aria-label="Search all chats" onclick={() => ((search.scope = null), q.trim() && run())}>×</button>
      </span>
    {:else}
      <span class="muted">All chats</span>
    {/if}
    <span class="grow"></span>
    <div class="modes" role="group" aria-label="Search by">
      <button type="button" aria-pressed={mode === 'words'} onclick={() => ((mode = 'words'), asked && run())}>Words</button>
      <button type="button" aria-pressed={mode === 'meaning'} disabled={!meaningOn} title={meaningOn ? '' : 'Turn on search by meaning below first'} onclick={() => ((mode = 'meaning'), asked && run())}>Meaning</button>
    </div>
  </div>

  {#if error}<p class="error">{error}</p>{/if}

  {#if results}
    {#if results.length === 0}
      <p class="muted">Nothing found{search.scope ? ' here' : ''}.{#if mode === 'meaning' && status && status.indexed < status.total} Messages are still being prepared for search by meaning ({pct}% done).{/if}</p>
    {:else}
      <ul class="results">
        {#each results as h (`${h.message_id}:${h.swipe_index}`)}
          <li>
            <button class="hit" onclick={() => search.jump(h.chat_id, h.message_id)}>
              <span class="meta small">
                <strong>{h.chat_title || `Chat ${h.chat_id}`}</strong>
                <span class="muted">· {h.author_name} · {when(h.created_at)}</span>
                {#if !h.active}<span class="badge" title="This text is in a swipe that is not the one shown">another swipe</span>{/if}
                {#if h.score !== undefined}<span class="badge" title="How close in meaning">{Math.round(h.score * 100)}%</span>{/if}
              </span>
              <span class="snippet">{#each marks(h.snippet, terms) as p, i (i)}{#if p.hit}<mark>{p.text}</mark>{:else}{p.text}{/if}{/each}</span>
            </button>
          </li>
        {/each}
      </ul>
      {#if next !== null}<button class="more" disabled={busy} onclick={() => run(true)}>{busy ? 'Loading…' : 'More results'}</button>{/if}
    {/if}
  {:else if !error}
    <p class="muted small">Words match the start of words: <em>drag</em> finds dragon. Put a phrase in quotes, and a minus before a word to leave it out. Every swipe is searched.</p>
  {/if}

  <section class="meaning">
    <label class="opt">
      <input type="checkbox" checked={meaningOn} onchange={(e) => setMeaning(e.currentTarget.checked)} />
      Search by meaning
    </label>
    <p class="muted small">Finds messages about what you describe even when the words differ. Turning it on downloads a model of about 130 MB once; your messages are then prepared in the background, paused while replies are written.</p>
    {#if meaningOn && status}
      {#if status.indexed < status.total}
        <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={status.total} aria-valuenow={status.indexed} aria-label="Messages prepared">
          <span style:width="{pct}%"></span>
        </div>
        <p class="small muted">{status.indexed.toLocaleString()} of {status.total.toLocaleString()} messages prepared.</p>
      {:else}
        <p class="small muted">All {status.total.toLocaleString()} messages are ready.</p>
      {/if}
    {/if}
  </section>
</div>

<style>
  .search { padding: 12px; display: grid; gap: 10px; max-width: 900px; padding-bottom: calc(16px + var(--kb, 0px)); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 160px; }
  .grow { flex: 1; }
  .small { font-size: 12px; }
  .chip { display: inline-flex; align-items: center; gap: 4px; padding: 0 0 0 8px; border: 1px solid var(--accent); border-radius: 999px; }
  .modes { display: flex; gap: 2px; }
  .modes button[aria-pressed='true'] { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 18%, transparent); }
  .results { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .hit { width: 100%; text-align: left; display: grid; gap: 4px; padding: 8px 10px; border: 1px solid var(--border); border-radius: 8px; background: var(--bg-2); }
  .hit:hover { border-color: var(--accent); }
  .meta { display: flex; gap: 6px; align-items: baseline; flex-wrap: wrap; }
  .snippet { white-space: pre-wrap; overflow-wrap: anywhere; }
  mark { background: color-mix(in srgb, var(--accent) 35%, transparent); color: inherit; border-radius: 2px; }
  .badge { padding: 0 6px; border-radius: 999px; border: 1px solid var(--border); }
  .more { justify-self: start; }
  .meaning { display: grid; gap: 4px; border-top: 1px solid var(--border); padding-top: 10px; }
  .opt { display: flex; gap: 8px; align-items: center; }
  .bar { height: 6px; border-radius: 3px; background: var(--border); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--accent); }
  p { margin: 0; }
</style>
