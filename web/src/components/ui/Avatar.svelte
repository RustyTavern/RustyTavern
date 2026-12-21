<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A character's picture, or their initial while there is none. A click enlarges it. -->
<script lang="ts">
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import { lightbox } from '../../lib/ui/lightbox.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  interface Props {
    /** The character, or null for someone without a library entry. */
    id: number | null;
    name: string;
    size?: number;
  }
  let { id, name, size = 36 }: Props = $props();

  $effect(() => {
    if (id !== null) void library.ensure().catch(() => undefined);
  });

  let failed = $state(false);
  const hash = $derived(id === null ? null : (library.byId(id)?.image ?? null));
  const src = $derived(avatarUrl(hash));
  const big = $derived(avatarUrl(hash, 'medium'));
  $effect(() => {
    void hash;
    failed = false;
  });
</script>

{#if src && !failed}
  <button class="avatar" style:width="{size}px" style:height="{size}px" title={t('common.avatar.enlarge', { name })} aria-label={t('common.avatar.enlarge', { name })} onclick={() => lightbox.show(big!, name)}>
    <img {src} alt="" width={size} height={size} loading="lazy" onerror={() => (failed = true)} />
  </button>
{:else}
  <span class="avatar ph" style:width="{size}px" style:height="{size}px" aria-hidden="true">{name.slice(0, 1).toUpperCase()}</span>
{/if}

<style>
  .avatar { flex: none; border-radius: 50%; background: var(--panel-2); display: grid; place-items: center; font-weight: 600; color: var(--muted); padding: 0; border: 0; overflow: hidden; cursor: zoom-in; }
  .ph { cursor: default; }
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
</style>
