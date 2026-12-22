<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The character library (LIB-03): the whole index is loaded once and
     filtered here, and only the rows on screen are drawn, so thousands of
     cards stay quick. Avatars are 384 px thumbnails, never originals. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import type { CharacterEntry, TagInfo } from '../../lib/api/types';
  import { apply, chunk, emptyFilter, tagCounts, type Filter, type SortKey } from '../../lib/library/filter';
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import { RandomPool, type RandomMode } from '../../lib/library/random';
  import VirtualList from '../ui/VirtualList.svelte';
  import CharacterCard from './CharacterCard.svelte';

  let { active = true }: { active?: boolean } = $props();

  const SAVED = 'rt.library.filter';
  // A phone gets fewer chips so the tag row never takes over the screen.
  let phone = $state(false);
  $effect(() => {
    const mq = window.matchMedia('(max-width: 720px)');
    phone = mq.matches;
    const on = () => (phone = mq.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  });
  const TAGS_SHOWN = $derived(phone ? 6 : 24);

  function restore(): Filter {
    try {
      const raw = sessionStorage.getItem(SAVED);
      if (raw) return { ...emptyFilter(), ...(JSON.parse(raw) as Partial<Filter>) };
    } catch {
      // Defaults.
    }
    return emptyFilter();
  }

  let filter = $state<Filter>(restore());
  let allTags = $state(false);
  let width = $state(0);

  // Rows just outside the drawn range are fetched early so a fast flick on a
  // phone lands on pictures already in the cache instead of blank tiles.
  const prefetched = new Set<string>();
  const PREFETCH_ROWS = 8;
  function prefetch(start: number, end: number): void {
    const from = Math.max(0, start - PREFETCH_ROWS);
    for (const r of rows.slice(from, end + PREFETCH_ROWS)) {
      for (const c of r) {
        const url = avatarUrl(c.image, 'list');
        if (!url || prefetched.has(url)) continue;
        prefetched.add(url);
        new Image().src = url;
      }
    }
  }
  let open = $state<CharacterEntry | null>(null);

  $effect(() => {
    sessionStorage.setItem(SAVED, JSON.stringify(filter));
  });

  $effect(() => {
    if (active) library.ensure().catch(() => undefined);
  });

  const shown = $derived(apply(library.characters, filter));
  const counts = $derived(tagCounts(library.characters));
  const tagById = $derived(new Map(library.tags.map((t) => [t.id, t])));
  const tagList = $derived(
    library.tags
      .filter((t) => counts.has(t.id))
      .sort((a, b) => Number(b.kind === 'folder') - Number(a.kind === 'folder') || (counts.get(b.id) ?? 0) - (counts.get(a.id) ?? 0)),
  );
  const visibleTags = $derived.by(() => {
    if (allTags) return tagList;
    const top = tagList.slice(0, TAGS_SHOWN);
    // A chosen tag stays visible even when it is not among the most used.
    for (const id of [...filter.tags, ...(filter.notTags ?? [])]) {
      const t = tagById.get(id);
      if (t && !top.includes(t)) top.push(t);
    }
    return top;
  });
  const columns = $derived(Math.max(2, Math.floor((width - 16) / 168)));
  const rows = $derived(chunk(shown, columns));

  // A chip cycles: show only these, then hide these, then off.
  function toggleTag(t: TagInfo) {
    filter.notTags ??= [];
    if (filter.tags.includes(t.id)) {
      filter.tags = filter.tags.filter((x) => x !== t.id);
      filter.notTags = [...filter.notTags, t.id];
    } else if (filter.notTags.includes(t.id)) {
      filter.notTags = filter.notTags.filter((x) => x !== t.id);
    } else {
      filter.tags = [...filter.tags, t.id];
    }
  }

  function chipState(t: TagInfo): 'on' | 'off' | '' {
    if (filter.tags.includes(t.id)) return 'on';
    if (filter.notTags?.includes(t.id)) return 'off';
    return '';
  }

  // Random picks come from what the filter shows; sorting does not change
  // which characters those are, so it does not start a new round.
  const RANDOM_MODE = 'rt.library.random';
  const pool = new RandomPool();
  let randomMode = $state<RandomMode>(sessionStorage.getItem(RANDOM_MODE) === 'unchatted' ? 'unchatted' : 'any');
  let randomPick = $state(false);
  const filterKey = $derived(JSON.stringify({ ...filter, sort: undefined }));

  function pickRandom() {
    sessionStorage.setItem(RANDOM_MODE, randomMode);
    const c = pool.pick(shown, randomMode, filterKey);
    if (!c) {
      app.toast(randomMode === 'unchatted' ? t('library.page.allChatted') : t('library.page.noMatch'), 'info');
      return;
    }
    open = c;
    randomPick = true;
  }

  function clear() {
    filter = { ...emptyFilter(), sort: filter.sort };
  }

  let importing = $state<{ done: number; total: number; failed: string[] } | null>(null);
  let fileInput: HTMLInputElement | undefined = $state();
  let dragging = $state(false);

  async function importFiles(files: File[]) {
    if (!files.length || importing) return;
    importing = { done: 0, total: files.length, failed: [] };
    let last: number | undefined;
    for (const f of files) {
      try {
        last = (await library.importFile(f)).id;
      } catch (e) {
        importing.failed.push(`${f.name}: ${errText(e)}`);
      }
      importing.done++;
    }
    const { total, failed } = importing;
    importing = null;
    if (failed.length) app.toast(t('library.page.importFailed', { done: total - failed.length, total, errors: failed.join(' ') }), 'error');
    else app.toast(total === 1 ? t('library.page.imported') : t('library.page.importedMany', { count: total }));
    if (total === 1 && last !== undefined) app.open({ kind: 'character', id: last });
  }

  let url = $state('');
  let fetching = $state(false);
  /** Progress and per-link outcomes of the last multi-link import. */
  let linkRun = $state<{ done: number; total: number; failed: { link: string; error: string }[]; existing: string[] } | null>(null);

  function linksOf(text: string): string[] {
    return [...new Set(text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean))];
  }
  const linkCount = $derived(linksOf(url).length);

  async function importUrl(again = false) {
    const links = linksOf(url);
    if (!links.length || fetching) return;
    if (links.length > 1) return importLinks(links);
    const link = links[0]!;
    fetching = true;
    linkRun = null;
    try {
      const r = await library.importUrl(link, again);
      url = '';
      if (r.existing) {
        app.toast(t('library.page.alreadyHave'), 'info', {
          label: t('library.page.importCopy'),
          run: () => {
            url = link;
            void importUrl(true);
          },
        });
      } else {
        app.toast(t('library.page.imported'));
      }
      app.open({ kind: 'character', id: r.id });
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      fetching = false;
    }
  }

  /** One link at a time, so a bad link never stops the rest. Failed links stay in the box for a retry. */
  async function importLinks(links: string[]) {
    fetching = true;
    const run = { done: 0, total: links.length, failed: [] as { link: string; error: string }[], existing: [] as string[] };
    linkRun = run;
    let added = 0;
    for (const link of links) {
      try {
        const r = await library.importUrl(link);
        if (r.existing) run.existing.push(link);
        else added++;
      } catch (e) {
        run.failed.push({ link, error: errText(e) });
      }
      run.done++;
    }
    url = run.failed.map((f) => f.link).join('\n');
    fetching = false;
    if (run.failed.length) app.toast(t('library.page.url.someFailed', { added, total: run.total }), 'error');
    else app.toast(t('library.page.importedMany', { count: added }));
  }

  async function newCharacter() {
    const name = await askText(t('library.page.newPrompt'));
    if (!name) return;
    try {
      app.open({ kind: 'character', id: await library.create(name) });
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function star(c: CharacterEntry) {
    try {
      await library.setFavorite(c, !c.favorite);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  const SORTS = [
    { value: 'name', label: 'library.page.sort.name' },
    { value: 'last_chat', label: 'library.page.sort.lastChat' },
    { value: 'chats', label: 'library.page.sort.chats' },
    { value: 'created', label: 'library.page.sort.created' },
  ] as const satisfies readonly { value: SortKey; label: string }[];
</script>

<div
  class={['lib', { dragging }]}
  bind:clientWidth={width}
  role="region"
  aria-label={t('library.page.label')}
  ondragover={(e) => {
    if (e.dataTransfer?.types.includes('Files')) {
      e.preventDefault();
      dragging = true;
    }
  }}
  ondragleave={(e) => {
    if (e.currentTarget === e.target) dragging = false;
  }}
  ondrop={(e) => {
    e.preventDefault();
    dragging = false;
    void importFiles([...(e.dataTransfer?.files ?? [])]);
  }}
>
  <div class="tools">
    <input type="search" placeholder={t('library.page.search')} bind:value={filter.q} aria-label={t('library.page.searchLabel')} />
    <Select value={filter.sort} label={t('library.page.sortBy')} options={SORTS.map((s) => ({ value: s.value, label: t(s.label) }))} onchange={(v) => (filter.sort = v as typeof filter.sort)} />
    <button class={{ on: filter.favorites }} aria-pressed={filter.favorites} onclick={() => (filter.favorites = !filter.favorites)}>{t('library.page.favorites')}</button>
    <span class="random">
      <button onclick={pickRandom} disabled={!library.loaded} title={t('library.page.randomHint')}>{t('library.page.random')}</button>
      <Select
        value={randomMode}
        label={t('library.page.randomFrom')}
        options={[{ value: 'any', label: t('library.page.randomAny') }, { value: 'unchatted', label: t('library.page.randomUnchatted') }]}
        onchange={(v) => (randomMode = v as RandomMode)}
      />
    </span>
    <button onclick={newCharacter}>{t('library.page.new')}</button>
    <button onclick={() => app.open({ kind: 'inbox' })} title={t('library.page.inboxHint')}>{t('library.page.inbox')}</button>
    <button onclick={() => app.open({ kind: 'link_library' })} title={t('library.page.linkSourcesHint')}>{t('library.page.linkSources')}</button>
    <button onclick={() => fileInput?.click()} disabled={!!importing}>
      {importing ? t('library.page.importing', { done: importing.done, total: importing.total }) : t('library.page.import')}
    </button>
    <input
      bind:this={fileInput}
      type="file"
      multiple
      accept=".png,.json,.charx,image/png,application/json"
      hidden
      onchange={(e) => {
        const files = [...(e.currentTarget.files ?? [])];
        e.currentTarget.value = '';
        void importFiles(files);
      }}
    />
  </div>

  <form
    class="url"
    onsubmit={(e) => {
      e.preventDefault();
      void importUrl();
    }}
  >
    <textarea
      rows="1"
      placeholder={t('library.page.url.placeholder')}
      bind:value={url}
      aria-label={t('library.page.url.label')}
      onkeydown={(e) => {
        if (e.key === 'Enter' && !e.shiftKey && linkCount <= 1) {
          e.preventDefault();
          void importUrl();
        }
      }}
    ></textarea>
    <button type="submit" disabled={!linkCount || fetching}>
      {#if fetching && linkRun}{t('library.page.url.progress', { done: linkRun.done, total: linkRun.total })}
      {:else if fetching}{t('library.page.url.downloading')}
      {:else if linkCount > 1}{t('library.page.url.submitMany', { count: linkCount })}
      {:else}{t('library.page.url.submit')}{/if}
    </button>
  </form>
  {#if linkRun && !fetching && (linkRun.failed.length || linkRun.existing.length)}
    <ul class="link-results" aria-label={t('library.page.url.results')}>
      {#each linkRun.failed as f (f.link)}
        <li class="bad"><span class="l">{f.link}</span> {f.error}</li>
      {/each}
      {#each linkRun.existing as l (l)}
        <li><span class="l">{l}</span> {t('library.page.url.existing')}</li>
      {/each}
    </ul>
  {/if}

  {#if tagList.length}
    <div class="tags" aria-label={t('library.page.tags.label')}>
      {#each visibleTags as tag (tag.id)}
        <button
          class={['chip', chipState(tag)]}
          style:--chip={tag.color ?? undefined}
          aria-pressed={chipState(tag) === 'on' ? 'true' : chipState(tag) === 'off' ? 'mixed' : 'false'}
          title={chipState(tag) === 'on' ? t('library.page.tags.showing') : chipState(tag) === 'off' ? t('library.page.tags.hiding') : t('library.page.tags.idle')}
          onclick={() => toggleTag(tag)}
        >
          {#if tag.kind === 'folder'}<span aria-label={t('library.page.tags.folder')}>▸</span>{/if}
          {tag.name}{#if tag.review}<span class="pend" title={t('library.page.tags.review')}>•</span>{/if}
          <span class="n">{counts.get(tag.id)}</span>
        </button>
      {/each}
      {#if tagList.length > TAGS_SHOWN}
        <button class="link" onclick={() => (allTags = !allTags)}>{allTags ? t('library.page.tags.fewer') : t('library.page.tags.all', { count: tagList.length })}</button>
      {/if}
      <button class="link" onclick={() => app.open({ kind: 'tags' })}>{t('library.page.tags.manage')}</button>
    </div>
  {/if}

  <div class="count muted">
    {#if library.loaded}
      {shown.length === library.characters.length ? t('library.page.count', { count: shown.length }) : t('library.page.countFiltered', { shown: shown.length, total: library.characters.length })}
      {#if filter.q || filter.tags.length || filter.notTags?.length || filter.favorites}<button class="link" onclick={clear}>{t('library.page.clearFilters')}</button>{/if}
    {/if}
  </div>

  <div class="grid">
    {#if library.error && !library.loaded}
      <p class="error pad">{library.error} <button onclick={() => library.load().catch(() => undefined)}>{t('common.action.retry')}</button></p>
    {:else if !library.loaded}
      <p class="muted pad">{t('library.page.loading')}</p>
    {:else if shown.length === 0}
      <p class="muted pad">
        {library.characters.length ? t('library.page.noMatch') : t('library.page.empty')}
      </p>
    {:else}
      <VirtualList items={rows} key={(r) => r.map((c) => c.id).join(',')} estimate={252} overscan={1200} {active} bottom={false} onrange={prefetch}>
        {#snippet row(r)}
          <div class="row" style:grid-template-columns="repeat({columns}, 1fr)">
            {#each r as c (c.id)}
              <div class="tile">
                <button class="open" onclick={() => (open = c)} aria-label={t('library.page.open', { name: c.name })}>
                  {#if avatarUrl(c.image, 'list')}
                    <img src={avatarUrl(c.image, 'list')} alt="" decoding="async" />
                  {:else}
                    <span class="ph" aria-hidden="true">{c.name.slice(0, 1)}</span>
                  {/if}
                  <span class="name">{c.name}</span>
                  {#if library.updates.has(c.id)}<span class="upd" title={t('library.page.updateHint')}>{t('library.page.update')}</span>{/if}
                  <span class="meta muted">{t('library.page.chats', { count: c.chats })}</span>
                </button>
                <button class={{ star: true, on: c.favorite }} aria-label={c.favorite ? t('library.page.unfavoriteName', { name: c.name }) : t('library.page.favoriteName', { name: c.name })} aria-pressed={c.favorite} onclick={() => star(c)}>★</button>
              </div>
            {/each}
          </div>
        {/snippet}
      </VirtualList>
    {/if}
  </div>
</div>

{#if open}
  {#key open.id}
    <CharacterCard
      character={open}
      {tagById}
      onclose={() => ((open = null), (randomPick = false))}
      onstar={() => open && star(open)}
      onanother={randomPick ? pickRandom : undefined}
    />
  {/key}
{/if}

<style>
  .upd { position: absolute; top: 6px; left: 6px; font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-pill); background: var(--accent); color: var(--bg); }
  .url { display: flex; gap: 6px; }
  .url textarea { flex: 1; min-width: 0; resize: vertical; field-sizing: content; max-height: 40vh; }
  .url button { align-self: flex-start; }
  .link-results { list-style: none; margin: 4px 0 0; padding: 0; font-size: var(--text-sm); display: flex; flex-direction: column; gap: 2px; }
  .link-results .bad { color: var(--danger); }
  .link-results .l { font-family: var(--mono); word-break: break-all; }
  .lib.dragging { outline: 2px dashed var(--accent); outline-offset: -6px; }
  .lib { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  .tools { display: flex; gap: 6px; padding: 8px; flex-wrap: wrap; flex: none; }
  .tools input { flex: 1; min-width: 160px; }
  .tools .on { background: var(--accent); color: var(--bg); }
  .random { display: flex; }
  .random button { border-top-right-radius: 0; border-bottom-right-radius: 0; }
  .random :global(.select) { border-top-left-radius: 0; border-bottom-left-radius: 0; border-left: none; }
  .tags { display: flex; gap: 4px; padding: 0 8px 6px; flex-wrap: wrap; flex: none; max-height: 30vh; overflow-y: auto; }
  @media (max-width: 720px) { .tags { max-height: 20vh; } }
  .chip { font-size: var(--text-sm); padding: 2px 8px; border-radius: var(--radius); border: 1px solid var(--chip, var(--border)); background: none; }
  .chip.on { background: var(--chip, var(--accent)); color: var(--bg); }
  .chip.off { text-decoration: line-through; opacity: 0.7; }
  .chip .n { opacity: 0.6; margin-left: 2px; }
  .chip .pend { color: var(--accent); margin-left: 2px; }
  .link { background: none; border: none; color: var(--accent); font-size: var(--text-sm); cursor: pointer; padding: 0 4px; }
  .count { padding: 0 10px 6px; font-size: var(--text-sm); flex: none; }
  .grid { flex: 1; min-height: 0; position: relative; }
  .pad { padding: 16px; }
  .row { display: grid; gap: 8px; padding: 4px 8px; }
  .tile { position: relative; }
  .open { display: grid; gap: 2px; width: 100%; padding: 0; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); overflow: hidden; text-align: left; }
  .open img, .ph { width: 100%; aspect-ratio: 2 / 3; object-fit: cover; display: block; background: var(--bg-2); max-height: 200px; }
  .ph { display: grid; place-items: center; font-size: var(--text-display); font-weight: 600; color: var(--muted); }
  .name { padding: 4px 8px 0; font-weight: 600; font-size: var(--text-md); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { padding: 0 8px 6px; font-size: var(--text-xs); }
  .star { position: absolute; top: 6px; right: 6px; border-radius: 50%; width: 30px; height: 30px; padding: 0; background: var(--scrim); border: none; color: var(--on-scrim); font-size: var(--text-xl); }
  .star.on { color: var(--star); }
</style>
