<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The collections one character is in. Saved at once, not with the card. -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import { collect } from '../../lib/library/actions';
  import { library } from '../../lib/library/library.svelte';
  import AddToCollection from './AddToCollection.svelte';

  let { characterId }: { characterId: number } = $props();

  const ids = $derived(library.places.get(characterId)?.collection_ids ?? []);
  const inside = $derived(library.collections.filter((c) => ids.includes(c.id)));
</script>

<div class="collections">
  {#each inside as c (c.id)}
    <span class="chip">
      {c.name}
      <button class="x" onclick={() => void collect([characterId], c, false)} aria-label={t('collections.removeFrom', { name: c.name })}>✕</button>
    </span>
  {/each}
  <AddToCollection ids={[characterId]} except={inside} />
</div>

<style>
  .collections { display: flex; gap: 4px; flex-wrap: wrap; align-items: center; }
  .chip { font-size: var(--text-sm); padding: 1px 4px 1px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); display: inline-flex; gap: 2px; align-items: center; overflow-wrap: anywhere; }
  .x { background: none; border: none; padding: 0 4px; font-size: var(--text-xs); cursor: pointer; color: inherit; }
</style>
