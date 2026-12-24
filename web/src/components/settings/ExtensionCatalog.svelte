<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The extension catalog (EXT-06), for admins. The server asks its site only
     when this is opened. -->
<script lang="ts">
  import { errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Extension, ExtensionCatalog, ExtensionOffer } from '../../lib/api/types';
  import { permissionText } from '../../lib/ext/permissions';
  import { t } from '../../lib/i18n/index.svelte';
  import ExtensionEffects from './ExtensionEffects.svelte';

  interface Props {
    installed: Extension[];
    onlook: (o: ExtensionOffer) => void;
    onclose: () => void;
  }
  let { installed, onlook, onclose }: Props = $props();

  let catalog = $state.raw<ExtensionCatalog | null>(null);
  let busy = $state(false);
  let error = $state('');

  async function load(fresh: boolean) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      catalog = await http.get<ExtensionCatalog>(`/api/extension-catalog?fresh=${fresh}`);
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }
  void load(false);
</script>

<section aria-labelledby="xc-title">
  <div class="head">
    <h2 id="xc-title">{t('extensions.catalog.title')}</h2>
    <button disabled={busy} onclick={() => load(true)}>{t('extensions.catalog.refresh')}</button>
    <button onclick={onclose}>{t('extensions.catalog.close')}</button>
  </div>
  <p class="muted small">{t('extensions.catalog.about')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if !catalog}
    {#if busy}<p class="muted">{t('common.state.loading')}</p>{/if}
  {:else if catalog.off}
    <p class="muted">{t('extensions.catalog.off')}</p>
  {:else if catalog.offers.length + catalog.unusable.length === 0}
    <p class="muted">{t('extensions.catalog.empty')}</p>
  {:else}
    <ul class="list">
      {#each catalog.offers as o (o.id)}
        <li>
          {const had = $derived(installed.find((e) => e.id === o.id)?.version)}
          <div class="head">
            <h3>{o.name}</h3>
            <button aria-label={t('extensions.catalog.lookHint', { name: o.name })} onclick={() => onlook(o)}>{t('extensions.catalog.look')}</button>
          </div>
          <p class="muted small">
            {o.author ? t('extensions.versionBy', { version: o.version, author: o.author }) : t('extensions.version', { version: o.version })}
            {#if had}· {t('extensions.catalog.installed', { version: had })}{/if}
          </p>
          {#if o.description}<p>{o.description}</p>{/if}
          <ExtensionEffects needs={o.needs} />
          {#if o.needs.length}
            <div class="small">
              <span class="muted">{t('extensions.needs')}</span>
              <ul>{#each o.needs as p (p)}<li>{permissionText(p, o.needs)}</li>{/each}</ul>
            </div>
          {/if}
        </li>
      {/each}
      {#each catalog.unusable as u (u.id)}
        <li class="muted small">{t('extensions.catalog.unusable', { name: u.name, reason: u.reason })}</li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  section { display: grid; gap: 8px; padding: 12px; border: 1px solid var(--border); border-radius: var(--radius); background: var(--bg-2); }
  .head { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  h2, h3 { margin: 0; font-size: var(--text-base); flex: 1; min-width: 0; overflow-wrap: anywhere; }
  p { margin: 0; overflow-wrap: anywhere; }
  .list { list-style: none; margin: 0; padding: 0; display: grid; gap: 12px; }
  .list > li { display: grid; gap: 6px; padding-top: 10px; border-top: 1px solid var(--border); }
  .list ul { margin: 2px 0 0; padding-left: 20px; }
  .small { font-size: var(--text-sm); }
</style>
