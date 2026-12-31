<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The values replies are written with (GEN-05, SYS-17): for all chats, a
     profile or a preset. The common ones come first. -->
<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import PickedPlace from './PickedPlace.svelte';
  import ReplyFields from './ReplyFields.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { Picked } from '../../lib/settings/picked.svelte';
  import { wanted } from '../../lib/settings/wanted.svelte';

  const picked = new Picked();
  onMount(() => picked.start());

  // Another page asked for a place. This page may have been open already.
  $effect(() => {
    const place = wanted.replies;
    if (place === null) return;
    wanted.replies = null;
    void untrack(() => picked.pick(place));
  });
</script>

<div class="replies">
  <h1>{t('settings.index.page.replies')}</h1>
  <p class="muted">{t('settings.generation.intro')}</p>
  <section><PickedPlace {picked} setting="replies.place" /></section>
  {#if !picked.ready}
    <p class="muted">{t('common.state.loading')}</p>
  {:else}
    {#key picked.settings}<ReplyFields {picked} />{/key}
  {/if}
</div>

<style>
  .replies { padding: 16px; max-width: 760px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
  section { min-width: 0; padding: 0 16px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
</style>
