<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The lore entries behind the swipe on screen (PRM-08). Replies made
     before these were kept show "not recorded", which is not an error. -->
<script lang="ts">
  import { errText } from '../../lib/app.svelte';
  import { http, qs } from '../../lib/api/http';
  import type { Message, MessageLore } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import LoreList from './LoreList.svelte';

  let { m }: { m: Message } = $props();

  let lore = $state<MessageLore | null>(null);
  let error = $state('');

  // Another swipe, or a continue that added entries, shows its own list.
  $effect(() => {
    const [id, swipe] = [m.id, m.active_swipe];
    void m.lore_count;
    let stale = false;
    http
      .get<MessageLore>(`/api/messages/${id}/lore` + qs({ swipe }))
      .then((l) => {
        if (stale) return;
        lore = l;
        error = '';
      })
      .catch((e) => {
        if (!stale) error = errText(e);
      });
    return () => {
      stale = true;
    };
  });
</script>

<div class="lore" role="region" aria-label={t('chat.lore.region')}>
  {#if error}
    <p class="error small">{error}</p>
  {:else if !lore}
    <p class="muted small">{t('common.state.loading')}</p>
  {:else if !lore.recorded}
    <p class="muted small">{t('chat.lore.notRecorded')}</p>
  {:else}
    <LoreList entries={lore.entries} />
  {/if}
</div>

<style>
  .lore { margin: 4px 0 8px; padding: 6px 8px; border-radius: var(--radius-sm); background: var(--panel-2); font-style: normal; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
</style>
