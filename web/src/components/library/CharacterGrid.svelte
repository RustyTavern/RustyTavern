<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Characters as a dense grid or a gallery of larger pictures (LIB-03,
     LIB-16). Only the rows near the screen are drawn. Pictures are
     thumbnails, never originals. -->
<script lang="ts">
  import type { SvelteSet } from 'svelte/reactivity';
  import type { CharacterEntry } from '../../lib/api/types';
  import { app } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { star } from '../../lib/library/actions';
  import { chunk } from '../../lib/library/filter';
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import { libraryView } from '../../lib/library/view.svelte';
  import VirtualList from '../ui/VirtualList.svelte';

  interface Props {
    characters: CharacterEntry[];
    active?: boolean;
    /** Set while characters are being picked: a click picks instead of opening. */
    picked?: SvelteSet<number>;
    onopen: (c: CharacterEntry) => void;
    /** On a creator's own page every card is by them. */
    showCreator?: boolean;
  }
  let { characters, active = true, picked, onopen, showCreator = true }: Props = $props();

  // `ahead` is how many rows past the drawn ones to fetch early, so a fast
  // flick on a phone lands on pictures already in the cache.
  const VIEWS = {
    grid: { size: 'list', tile: 168, least: 2, ahead: 8 },
    gallery: { size: 'gallery', tile: 290, least: 1, ahead: 2 },
  } as const;

  let width = $state(0);
  const gallery = $derived(libraryView.current === 'gallery');
  const view = $derived(VIEWS[libraryView.current]);
  const columns = $derived(Math.max(view.least, Math.floor((width - 16) / view.tile)));
  const rows = $derived(chunk(characters, columns));
  const estimate = $derived(gallery ? Math.round(Math.min(((width - 16) / columns) * 1.5, window.innerHeight * 0.62)) + 70 : 252);

  const prefetched = new Set<string>();
  function prefetch(start: number, end: number): void {
    for (const r of rows.slice(Math.max(0, start - view.ahead), end + view.ahead)) {
      for (const c of r) {
        const url = avatarUrl(c.image, view.size);
        if (!url || prefetched.has(url)) continue;
        prefetched.add(url);
        new Image().src = url;
      }
    }
  }

  function click(c: CharacterEntry) {
    if (!picked) onopen(c);
    else if (!picked.delete(c.id)) picked.add(c.id);
  }
</script>

<div class="fill" bind:clientWidth={width}>
  {#if width}
    {#key libraryView.current}
      <VirtualList items={rows} key={(r) => r.map((c) => c.id).join(',')} {estimate} overscan={1200} {active} bottom={false} onrange={prefetch}>
        {#snippet row(r)}
          <div class={['row', { gallery }]} style:grid-template-columns="repeat({columns}, minmax(0, 1fr))">
            {#each r as c (c.id)}
              <div class={['tile', { picked: picked?.has(c.id) }]}>
                <button
                  class="open"
                  onclick={() => click(c)}
                  role={picked ? 'checkbox' : undefined}
                  aria-checked={picked?.has(c.id)}
                  aria-label={picked ? t('collections.pick', { name: c.name }) : t('library.page.open', { name: c.name })}
                >
                  {#if avatarUrl(c.image, view.size)}
                    <img src={avatarUrl(c.image, view.size)} alt="" decoding="async" />
                  {:else}
                    <span class="ph" aria-hidden="true">{c.name.slice(0, 1)}</span>
                  {/if}
                  <span class="name">{c.name}</span>
                  {#if library.updates.has(c.id)}<span class="upd" title={t('library.page.updateHint')}>{t('library.page.update')}</span>{/if}
                  <span class="meta muted">{t('library.page.chats', { count: c.chats })}</span>
                </button>
                {#if gallery && showCreator && c.creator}
                  {const creator = $derived(c.creator)}
                  <button class="by" title={t('collections.creator.open', { creator })} onclick={() => app.open({ kind: 'creator', name: creator })}>{t('library.card.by', { creator })}</button>
                {/if}
                {#if picked}
                  <span class="tick" aria-hidden="true">{picked.has(c.id) ? '✓' : ''}</span>
                {:else}
                  <button class={{ star: true, on: c.favorite }} aria-label={c.favorite ? t('library.page.unfavoriteName', { name: c.name }) : t('library.page.favoriteName', { name: c.name })} aria-pressed={c.favorite} onclick={() => star(c)}>★</button>
                {/if}
              </div>
            {/each}
          </div>
        {/snippet}
      </VirtualList>
    {/key}
  {/if}
</div>

<style>
  .fill { height: 100%; }
  .row { display: grid; gap: 8px; padding: 4px 8px; }
  .tile { position: relative; display: flex; flex-direction: column; background: var(--panel); border: 1px solid var(--border); border-radius: 10px; overflow: hidden; }
  .tile.picked { border-color: var(--accent); outline: 2px solid var(--accent); outline-offset: -2px; }
  .open { display: grid; gap: 2px; width: 100%; padding: 0; background: none; border: none; border-radius: 0; text-align: left; }
  .open img, .ph { width: 100%; aspect-ratio: 2 / 3; object-fit: cover; display: block; background: var(--bg-2); max-height: 200px; }
  .gallery .open img, .gallery .ph { max-height: 62vh; }
  .ph { display: grid; place-items: center; font-size: 40px; font-weight: 600; color: var(--muted); }
  .name { padding: 4px 8px 0; font-weight: 600; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .gallery .name { font-size: 15px; }
  .meta { padding: 0 8px 6px; font-size: 11px; }
  .by { align-self: flex-start; max-width: 100%; min-height: 32px; margin-top: -4px; padding: 0 8px 6px; background: none; border: none; color: var(--accent); font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .upd { position: absolute; top: 6px; left: 6px; font-size: 11px; padding: 1px 6px; border-radius: 999px; background: var(--accent); color: var(--bg); }
  .star { position: absolute; top: 6px; right: 6px; border-radius: 50%; width: 30px; height: 30px; padding: 0; background: rgb(0 0 0 / 0.5); border: none; color: #ccc; font-size: 16px; }
  .star.on { color: #f5c542; }
  .tick { position: absolute; top: 6px; right: 6px; width: 26px; height: 26px; display: grid; place-items: center; border-radius: 6px; border: 2px solid var(--accent); background: var(--panel); color: var(--accent); font-weight: 700; pointer-events: none; }
</style>
