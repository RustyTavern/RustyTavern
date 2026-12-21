<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A picture shown large in the middle; a tap anywhere outside it closes it. -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { lightbox } from '../../lib/ui/lightbox.svelte';
  import { t } from '../../lib/i18n/index.svelte';
</script>

{#if lightbox.shown}
  <div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && lightbox.close()} {@attach closable(() => lightbox.close())}>
    <img src={lightbox.shown.src} alt={lightbox.shown.name} />
    <button class="close" aria-label={t('common.action.close')} onclick={() => lightbox.close()}>×</button>
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; background: rgb(0 0 0 / 0.8); display: grid; place-items: center; z-index: 40; padding: 12px; }
  img { max-width: 100%; max-height: 100%; object-fit: contain; border-radius: var(--radius); }
  .close { position: absolute; top: 8px; right: 8px; font-size: 22px; line-height: 1; }
</style>
