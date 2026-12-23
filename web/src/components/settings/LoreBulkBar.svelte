<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What to do with the entries picked in a lorebook (PRM-12): move or copy
     them to another book, or delete them. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  interface Props {
    count: number;
    /** The books entries can go to: every book but the open one. */
    targets: { id: number; name: string }[];
    /** A request is running. */
    busy: boolean;
    ontransfer: (mode: 'move' | 'copy', to: number) => void;
    ondelete: () => void;
    onclear: () => void;
  }
  let { count, targets, busy, ontransfer, ondelete, onclear }: Props = $props();

  let picked = $state('');
  // The chosen book can be deleted or opened while it is chosen.
  const to = $derived(targets.find((b) => String(b.id) === picked)?.id);
  const options = $derived([
    { value: '', label: t('settings.worldInfo.bulk.pick'), disabled: true },
    ...targets.map((b) => ({ value: String(b.id), label: b.name })),
  ]);
</script>

<div class="bulk" role="toolbar" aria-label={t('settings.worldInfo.bulk.toolbar')}>
  <span aria-live="polite">{t('settings.worldInfo.bulk.count', { count })}</span>
  {#if targets.length}
    <Select value={to === undefined ? '' : picked} {options} label={t('settings.worldInfo.bulk.target')} onchange={(v) => (picked = v)} />
    <button disabled={busy || to === undefined} onclick={() => to !== undefined && ontransfer('move', to)}>{t('settings.worldInfo.bulk.move')}</button>
    <button disabled={busy || to === undefined} onclick={() => to !== undefined && ontransfer('copy', to)}>{t('settings.worldInfo.bulk.copy')}</button>
  {/if}
  <button class="danger" disabled={busy} onclick={ondelete}>{t('settings.worldInfo.bulk.delete')}</button>
  <button onclick={onclear}>{t('settings.worldInfo.bulk.clear')}</button>
</div>

<style>
  .bulk { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 6px 10px; font-size: var(--text-lg); }
  .danger { color: var(--danger); }
</style>
