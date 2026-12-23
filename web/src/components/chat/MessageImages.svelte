<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The images of a message as thumbnails; the original loads only when one
     is opened. -->
<script lang="ts">
  import { imageUrl, thumbUrl } from '../../lib/chat/attachments';
  import { lightbox } from '../../lib/ui/lightbox.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { hashes }: { hashes: string[] } = $props();
</script>

{#if hashes.length}
  <div class="images">
    {#each hashes as h, i (h)}
      <button type="button" class="thumb" aria-label={t('chat.attach.open', { n: String(i + 1) })} onclick={() => lightbox.show(imageUrl(h), t('chat.attach.image', { n: String(i + 1) }))}>
        <img src={thumbUrl(h)} alt={t('chat.attach.image', { n: String(i + 1) })} loading="lazy" />
      </button>
    {/each}
  </div>
{/if}

<style>
  .images { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 6px; }
  .thumb { padding: 0; border: 1px solid var(--border); border-radius: var(--radius-md); overflow: hidden; background: var(--bg-2); line-height: 0; }
  .thumb img { display: block; max-width: min(240px, 60vw); max-height: 240px; object-fit: contain; }
</style>
