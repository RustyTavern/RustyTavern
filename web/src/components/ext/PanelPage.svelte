<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A panel an extension added, drawn by the app from its description. -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import { press } from '../../lib/ext/press';
  import { registry } from '../../lib/ext/registry.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import PanelNodes from './PanelNodes.svelte';

  let { extension, panel }: { extension: string; panel: string } = $props();
  const p = $derived(registry.panel(extension, panel));
  const starting = $derived(registry.status[extension]?.state === 'starting');
</script>

<div class="panel" data-testid="extension-panel">
  {#if p}
    <header>
      <h1>{p.title}</h1>
      <!-- Always there, so a panel cannot pass for a page of the app. -->
      <span class="muted">{t('extensions.from', { name: p.by })}</span>
    </header>
    <PanelNodes nodes={p.nodes} onpress={(node, value) => void press(p, `panel:${p.id}`, { view: p.view, node, value })} />
  {:else if starting}
    <p class="muted">{t('extensions.status.starting')}</p>
  {:else}
    <p class="muted">{t('extensions.panelGone')}</p>
    <div><button onclick={(e) => void app.openSettingsPage({ kind: 'extensions' }, e)}>{t('extensions.openExtensions')}</button></div>
  {/if}
</div>

<style>
  .panel { padding: 16px; max-width: 640px; display: grid; gap: 12px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-2xl); overflow-wrap: anywhere; }
  header span { font-size: var(--text-sm); }
  p { margin: 0; }
</style>
