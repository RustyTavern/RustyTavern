<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Make, rename and delete character collections (LIB-16). -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import { library } from '../../lib/library/library.svelte';
  import { membersOf } from '../../lib/library/shelves';
  import { modal } from '../../lib/ui/modal.svelte';
  import ShelfSection from '../ShelfSection.svelte';

  let { onclose }: { onclose: () => void } = $props();
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="cs-characters">
  <div class="dialog">
    <ShelfSection
      kind="characters"
      title={t('collections.title')}
      about={t('collections.about')}
      add={t('collections.new')}
      shelves={library.collections}
      count={(id) => t('collections.count', { count: membersOf(library.places, id).size })}
    />
    <div class="end"><button onclick={onclose}>{t('common.action.close')}</button></div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 14px; }
  .end { display: flex; justify-content: flex-end; }
</style>
