<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every card in the library by one creator (LIB-16). -->
<script lang="ts">
  import type { CharacterEntry } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { apply, emptyFilter } from '../../lib/library/filter';
  import { library } from '../../lib/library/library.svelte';
  import { byCreator } from '../../lib/library/shelves';
  import CharacterGrid from '../library/CharacterGrid.svelte';
  import ViewToggle from '../library/ViewToggle.svelte';
  import CharacterCard from './CharacterCard.svelte';

  let { name, active = true }: { name: string; active?: boolean } = $props();

  $effect(() => {
    if (active) library.ensure().catch(() => undefined);
  });

  let open = $state<CharacterEntry | null>(null);
  const cards = $derived(apply(byCreator(library.characters, name), emptyFilter()));
  const tagById = $derived(new Map(library.tags.map((x) => [x.id, x])));
</script>

<div class="creator">
  <header>
    <h1>{t('collections.creator.title', { creator: name })}</h1>
    {#if library.loaded}<span class="muted">{t('library.page.count', { count: cards.length })}</span>{/if}
    <ViewToggle />
  </header>
  <div class="grid">
    {#if library.error && !library.loaded}
      <p class="error pad">{library.error} <button onclick={() => library.load().catch(() => undefined)}>{t('common.action.retry')}</button></p>
    {:else if !library.loaded}
      <p class="muted pad">{t('library.page.loading')}</p>
    {:else if !cards.length}
      <p class="muted pad">{t('collections.creator.none', { creator: name })}</p>
    {:else}
      <CharacterGrid characters={cards} {active} showCreator={false} onopen={(c) => (open = c)} />
    {/if}
  </div>
</div>

{#if open}
  {#key open.id}
    <CharacterCard character={open} {tagById} creatorShown onclose={() => (open = null)} />
  {/key}
{/if}

<style>
  .creator { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  header { display: flex; gap: 4px 12px; align-items: center; flex-wrap: wrap; padding: 8px 10px; flex: none; }
  h1 { margin: 0; font-size: var(--text-3xl); overflow-wrap: anywhere; flex: 1; }
  .grid { flex: 1; min-height: 0; }
  .pad { padding: 16px; }
</style>
