<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Whether an extension contacts servers, costs money or changes chats. -->
<script lang="ts">
  import { effects } from '../../lib/ext/effects';
  import { t } from '../../lib/i18n/index.svelte';

  let { needs, island = false }: { needs: string[]; island?: boolean } = $props();
  const e = $derived(effects(needs, island));
  const TEXT = { no: 'extensions.effects.no', yes: 'extensions.effects.yes', could: 'extensions.effects.can' } as const;
  const rows = $derived([
    { what: t('extensions.effects.servers'), is: e.servers },
    { what: t('extensions.effects.money'), is: e.money },
    { what: t('extensions.effects.chats'), is: e.chats },
  ]);
</script>

<ul>
  {#each rows as r (r.what)}<li class={r.is === 'no' ? 'muted' : 'does'}>{t(TEXT[r.is], { what: r.what })}</li>{/each}
</ul>

<style>
  ul { margin: 0; padding: 0; list-style: none; display: flex; flex-wrap: wrap; gap: 4px 8px; font-size: var(--text-sm); }
  li { padding: 1px 8px; border: 1px solid var(--border); border-radius: var(--radius-pill); }
  .does { border-color: var(--accent); }
</style>
