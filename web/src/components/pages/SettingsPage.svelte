<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Settings (ARCHITECTURE.md 13.1): the index with its find box, and next to it
     the overview or the open page. Where only one of them fits, the index
     comes first, with what is in use above it, and back returns to it. -->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { app } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Extension } from '../../lib/api/types';
  import { unread } from '../../lib/chat/unread.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { bringIntoView } from '../../lib/settings/mark';
  import { opens } from '../../lib/settings/opens';
  import { findSettings, indexFor, PAGES, pageShown, type Found, type PageId, type Viewer } from '../../lib/settings/pages';
  import { holdsSettingsPages } from '../../lib/settings/place';
  import { showsRemote, windowEngine } from '../../lib/settings/window';
  import { back, typing } from '../../lib/ui/back.svelte';
  import { longChats } from '../../lib/settings/longChats';
  import Overview from '../settings/Overview.svelte';
  import { loadView } from '../settings/views';
  import Icon from '../ui/Icon.svelte';

  let { active = true }: { active?: boolean } = $props();

  holdsSettingsPages();

  /** The index and a page fit side by side from this width of the pane, not the window. */
  const BOTH = 640;
  let measured = $state(0);
  // A hidden tab measures nothing; it keeps the layout it had.
  // No pane is wider than its window, so a phone never starts with both.
  let width = $state(Math.min(BOTH, window.innerWidth));
  $effect(() => {
    if (measured) width = measured;
  });
  const narrow = $derived(width < BOTH);

  let systemPrompts = $state(false);
  const viewer = $derived<Viewer>({
    admin: !!app.me?.admin,
    st: app.stEnabled,
    window: !!windowEngine,
    remote: showsRemote,
    notify: unread.notifySupported,
    systemPrompts,
    summaryInside: longChats({}, app.userSettings).summary_position === 'depth',
  });
  const groups = $derived(indexFor(viewer));

  const chosen = $derived(app.settingsAt.page && pageShown(app.settingsAt.page, viewer) ? app.settingsAt.page : null);
  const open = $derived<PageId | null>(chosen);
  const overview = $derived(!narrow && !open);
  /** The row of the index that stands for the open page. */
  const row = $derived(open && (PAGES[open].under ?? open));
  const indexOnly = $derived(narrow && (app.settingsAt.index || !open));

  // Leaving a page drops it, so it is fresh the next time. One that holds
  // typed text or unsaved changes stays alive instead, and nothing is lost.
  let alive = $state<PageId[]>([]);
  const typed = new SvelteSet<PageId>();
  $effect.pre(() => {
    const now = open;
    untrack(() => {
      alive = alive.filter((p) => p === now || typed.has(p) || app.guards.pending(`settings/${PAGES[p].kind ?? p}`));
      if (now && !alive.includes(now)) alive.push(now);
    });
  });

  // ---- finding ---------------------------------------------------------------

  let query = $state('');
  let findBox = $state<HTMLInputElement>();
  let list = $state<HTMLUListElement>();
  const asked = $derived(query.trim());
  const found = $derived(asked ? findSettings(asked, viewer) : []);
  const pageHidden = $derived(indexOnly || !!asked);

  function pick(f: Found, e?: MouseEvent) {
    void app.openSettingsPage(f.page, e, f.setting ?? undefined);
    if (e && (e.ctrlKey || e.metaKey || e.button === 1)) return;
    query = '';
    if (!f.setting) void focusPage(f.page);
  }

  function findKey(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === 'Escape' && query) query = '';
    else if (e.key === 'ArrowDown' && found.length) rows()[0]?.focus();
    else if (e.key === 'Enter' && found[0]) pick(found[0]);
    else return;
    e.preventDefault();
  }

  const rows = () => [...(list?.querySelectorAll('button') ?? [])];

  function resultKey(e: KeyboardEvent) {
    const all = rows();
    const at = all.indexOf(e.target as HTMLButtonElement);
    if (e.key === 'ArrowDown') all[Math.min(at + 1, all.length - 1)]?.focus();
    else if (e.key === 'ArrowUp') (at > 0 ? all[at - 1] : findBox)?.focus();
    else if (e.key === 'Escape') {
      query = '';
      findBox?.focus();
    } else return;
    e.preventDefault();
  }

  // ---- moving between the index and a page -----------------------------------

  let nav = $state<HTMLElement>();
  const pageEls = $state<Partial<Record<PageId, HTMLElement>>>({});

  async function focusPage(p: PageId) {
    await tick();
    pageEls[p]?.focus({ preventScroll: true });
  }

  function turn(p: PageId) {
    const { onclick, onauxclick } = opens(p);
    return {
      onclick: (e: MouseEvent) => {
        onclick(e);
        query = '';
        // The row it came from is gone.
        if (narrow) void focusPage(p);
      },
      onauxclick,
    };
  }

  function toOverview() {
    query = '';
    app.showSettingsOverview();
  }

  async function toIndex() {
    const from = row;
    app.showSettingsIndex();
    await tick();
    nav?.querySelector<HTMLElement>(`[data-page="${from}"]`)?.focus();
  }

  $effect(() => {
    // A page opened over another view goes back to that view instead.
    if (narrow && !indexOnly && nav && !app.over) return back.push({ close: () => void toIndex(), el: nav.parentElement ?? undefined, esc: false });
  });

  $effect(() => {
    const mark = app.settingsMark;
    const el = open && pageEls[open];
    if (mark && el) return untrack(() => bringIntoView(el, mark.setting));
  });

  // ---- what the index has to know --------------------------------------------

  /** Updates waiting for an admin; checks only record them, so this is where they are noticed. */
  let extensionUpdates = $state(0);
  async function countUpdates() {
    if (!app.me?.admin) return;
    // Only a hint: the Extensions page says what went wrong.
    const all = await http.get<Extension[]>('/api/extensions').catch(() => []);
    extensionUpdates = all.filter((e) => e.source?.update).length;
  }

  async function lookForSystemPrompts() {
    const r = await http.get<{ system_prompts?: unknown[] }>('/api/formats').catch(() => null);
    if (r) systemPrompts = !!r.system_prompts?.length;
  }

  onMount(() => {
    void countUpdates();
    return app.onAnyEvent((e) => e.kind === 'extension' && void countUpdates());
  });
</script>

{#snippet results()}
  <div class="results">
    <p class="count" role="status">{found.length ? t('settings.index.results', { count: found.length, query: asked }) : t('settings.index.none', { query: asked })}</p>
    <ul bind:this={list}>
      {#each found as f (`${f.page} ${f.setting}`)}
        <li>
          <button data-found={f.setting ? `${f.page}:${f.setting}` : f.page} onclick={(e) => pick(f, e)} onauxclick={(e) => e.button === 1 && pick(f, e)} onkeydown={resultKey}>
            <span class="what">
              <span class="name">{f.name}</span>
              {#if f.setting}<span class="muted small">{PAGES[f.page].title()}</span>{/if}
              {#if f.help}<span class="muted small help">{f.help}</span>{/if}
            </span>
            <Icon name="chevron" />
          </button>
        </li>
      {/each}
    </ul>
  </div>
{/snippet}

<div class={['settings', { narrow }]} bind:clientWidth={measured}>
  <nav class={{ away: narrow && !indexOnly }} aria-label={t('settings.index.label')} bind:this={nav}>
    <h1>{t('settings.index.title')}</h1>
    <input
      type="search"
      bind:this={findBox}
      bind:value={query}
      placeholder={t('settings.index.find')}
      aria-label={t('settings.index.find')}
      autocomplete="off"
      onfocus={lookForSystemPrompts}
      onkeydown={findKey}
    />
    {#if narrow && asked}
      {@render results()}
    {:else}
      {#if narrow}
        <div class="in-use"><Overview /></div>
      {:else}
        <ul class="first"><li><button aria-current={overview ? 'page' : undefined} onclick={toOverview}>{t('settings.overview.title')}</button></li></ul>
      {/if}
      {#each groups as g (g.pages[0])}
        <h2>{g.title()}</h2>
        <ul>
          {#each g.pages as p (p)}
            <li>
              <button data-page={p} aria-current={!indexOnly && row === p ? 'page' : undefined} {...turn(p)}>
                <span>{PAGES[p].title()}</span>
                {#if p === 'extensions' && extensionUpdates}<span class="badge">{t('extensions.source.waiting', { count: extensionUpdates })}</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/each}
    {/if}
  </nav>

  <div class={['side', { away: indexOnly }]}>
    {#if narrow}
      <button class="back" onclick={toIndex}><Icon name="chevron" /> {t('settings.index.back')}</button>
    {:else if asked}
      {@render results()}
    {/if}
    {#if overview}
      <div class={['page', 'overview', { away: pageHidden }]} role="region" aria-label={t('settings.overview.title')} tabindex="-1">
        <h1>{t('settings.overview.title')}</h1>
        <Overview {viewer} />
      </div>
    {/if}
    {#each alive as p (p)}
      <div
        class={['page', { away: pageHidden || p !== open }]}
        data-settings-page={p}
        role="region"
        aria-label={PAGES[p].title()}
        tabindex="-1"
        bind:this={pageEls[p]}
        oninputcapture={(e) => typing(e as unknown as KeyboardEvent) && typed.add(p)}
      >
        {#await loadView(p)}
          <p class="muted pad">{t('shell.tabs.loading')}</p>
        {:then View}
          <View active={active && !pageHidden && p === open} />
        {:catch}
          <p class="error pad">{t('shell.tabs.pageFailed')}</p>
        {/await}
      </div>
    {/each}
  </div>
</div>

<style>
  .settings { height: 100%; min-height: 0; display: grid; grid-template-columns: 236px minmax(0, 1fr); }
  .settings.narrow { grid-template-columns: minmax(0, 1fr); }
  .away { display: none !important; }
  nav { overflow-y: auto; min-height: 0; padding: 12px 8px calc(16px + var(--kb)); border-right: 1px solid var(--border); background: var(--bg-2); }
  .narrow nav { border-right: 0; background: none; padding: 16px 16px calc(16px + var(--kb)); }
  nav h1 { margin: 4px 8px 10px; font-size: var(--text-2xl); }
  .narrow nav h1 { margin: 0 0 10px; font-size: var(--text-4xl); }
  nav h2 { margin: 14px 8px 2px; font-size: var(--text-sm); font-weight: 600; color: var(--muted); }
  input[type='search'] { width: 100%; }
  ul { list-style: none; margin: 0; padding: 0; }
  nav li button, .results li button { width: 100%; display: flex; align-items: center; justify-content: space-between; gap: 8px; text-align: left; border: 0; background: none; border-radius: var(--radius-sm); }
  nav li button { min-height: 34px; padding: 4px 8px; }
  .narrow nav li button { min-height: 44px; }
  nav li button:hover, .results li button:hover { background: var(--panel); }
  nav li button[aria-current] { background: var(--panel); box-shadow: inset 3px 0 0 var(--accent); }
  .badge { font-size: var(--text-xs); color: var(--accent); }
  .side { min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  .page { flex: 1; min-height: 0; overflow-y: auto; outline: none; }
  .overview { padding: 16px; display: grid; grid-template-columns: minmax(0, 760px); align-content: start; gap: 14px; }
  .overview h1 { margin: 0; font-size: var(--text-4xl); }
  .in-use { margin-top: 14px; }
  .first { margin-top: 10px; }
  .back { flex: none; align-self: flex-start; display: flex; align-items: center; gap: 4px; min-height: 44px; margin: 4px 8px 0; border: 0; background: none; color: var(--accent); }
  .back :global(svg) { transform: rotate(180deg); }
  .results { overflow-y: auto; min-height: 0; padding: 16px; }
  .narrow .results { padding: 10px 0 0; overflow: visible; }
  .count { margin: 0 0 8px; color: var(--muted); }
  .results li button { min-height: 44px; padding: 8px; border-bottom: 1px solid var(--border); border-radius: 0; }
  .results li :global(svg) { flex: none; color: var(--muted); }
  .what { min-width: 0; display: grid; gap: 2px; }
  .name { overflow-wrap: anywhere; }
  .help { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .small { font-size: var(--text-sm); }
  .pad { padding: 16px; }
  .page :global([data-marked]) { outline: 2px solid var(--accent); outline-offset: 4px; border-radius: var(--radius-sm); background: color-mix(in srgb, var(--accent) 12%, transparent); }
</style>
