<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The less common settings of a section. Says how many it holds and how
     many were changed, and stays as it was left on this device. -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { foldOpen, keepFold } from '../../lib/settings/folds';

  let { id, title, count, changed, children }: { id: string; title: string; count: number; changed: number; children: Snippet } = $props();

  // svelte-ignore state_referenced_locally
  let open = $state(foldOpen(id));
</script>

<!-- `open` is bound after this handler runs, so it reads the element. -->
<details bind:open ontoggle={(e) => keepFold(id, e.currentTarget.open)}>
  <summary>
    <Icon name="chevron" size={18} />
    <span class="title">{title}</span>
    <span class="muted small">{t('settings.row.count', { count })}{#if changed}{' · '}{t('settings.row.countChanged', { count: changed })}{/if}</span>
  </summary>
  {@render children()}
</details>

<style>
  summary { display: flex; flex-wrap: wrap; align-items: center; gap: 2px 8px; min-height: 48px; cursor: pointer; list-style: none; }
  summary::-webkit-details-marker { display: none; }
  details[open] > summary > :global(svg) { transform: rotate(90deg); }
  .title { flex: 1; font-weight: 600; }
  .small { font-size: var(--text-sm); }
</style>
