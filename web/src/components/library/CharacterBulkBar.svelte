<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What to do with the characters picked in the library (LIB-16). -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import type { Shelf } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { collect } from '../../lib/library/actions';
  import AddToCollection from './AddToCollection.svelte';

  interface Props {
    ids: number[];
    /** The collection the library shows, if any. */
    collection: Shelf | undefined;
    /** Every character shown is picked. */
    all: boolean;
    onall: () => void;
    ondone: () => void;
  }
  let { ids, collection, all, onall, ondone }: Props = $props();

  let busy = $state(false);

  function added(to: Shelf) {
    app.toast(t('collections.added', { count: ids.length, name: to.name }));
    ondone();
  }

  async function remove(from: Shelf) {
    const count = ids.length;
    busy = true;
    try {
      if (!(await collect(ids, from, false))) return;
      app.toast(t('collections.removed', { count, name: from.name }));
      ondone();
    } finally {
      busy = false;
    }
  }
</script>

<div class="bulk" role="toolbar" aria-label={t('collections.toolbar')}>
  <label class="all"><input type="checkbox" checked={all} onchange={onall} /> {t('collections.allShown')}</label>
  <span aria-live="polite">{t('collections.selected', { count: ids.length })}</span>
  <AddToCollection {ids} except={collection ? [collection] : []} onadded={added} />
  {#if collection}
    <button disabled={busy || !ids.length} onclick={() => void remove(collection)}>{t('collections.removeFrom', { name: collection.name })}</button>
  {/if}
</div>

<style>
  .bulk { display: flex; gap: 6px 12px; flex-wrap: wrap; align-items: center; padding: 6px 8px; border-block: 1px solid var(--border); background: var(--panel); font-size: var(--text-md); flex: none; }
  .all { display: flex; align-items: center; gap: 6px; min-height: 36px; }
</style>
