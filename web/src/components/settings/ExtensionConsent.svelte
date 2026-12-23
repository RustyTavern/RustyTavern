<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What an extension will be able to do, before it is turned on. -->
<script lang="ts">
  import type { Extension } from '../../lib/api/types';
  import { hostsOf, permissionText, readsContent } from '../../lib/ext/permissions';
  import { t } from '../../lib/i18n/index.svelte';
  import { trapFocus } from '../../lib/ui/focusTrap';
  import { modal } from '../../lib/ui/modal.svelte';
  import ExtensionEffects from './ExtensionEffects.svelte';

  interface Props {
    extension: Extension;
    busy: boolean;
    error: string;
    onagree: () => void;
    onclose: () => void;
  }
  let { extension: e, busy, error, onagree, onclose }: Props = $props();
  const hosts = $derived(hostsOf(e));
</script>

<div class="modal" role="dialog" aria-modal="true" aria-labelledby="ec-title" aria-describedby="ec-what" {@attach modal(onclose)}>
  <form
    class="dialog"
    {@attach trapFocus()}
    onsubmit={(ev) => {
      ev.preventDefault();
      onagree();
    }}
  >
    <h2 id="ec-title">{t('extensions.consent.title', { name: e.name })}</h2>
    <p class="muted small">{e.author ? t('extensions.versionBy', { version: e.version, author: e.author }) : t('extensions.version', { version: e.version })}</p>
    <ExtensionEffects needs={e.needs} island={e.st_key !== null} />
    <div id="ec-what">
      {#if e.full_access}
        <p class="error">{t('extensions.consent.full')}</p>
      {:else}
        {#if e.needs.length}
          <p>{t('extensions.consent.intro')}</p>
          <ul>
            {#each e.needs as p (p)}<li>{permissionText(p, e.needs)}</li>{/each}
          </ul>
        {:else}
          <p>{t('extensions.consent.nothing')}</p>
        {/if}
        {#if hosts.length && readsContent(e)}<p>{t('extensions.consent.sends', { hosts: hosts.join(', ') })}</p>{/if}
        <p class="muted small">{e.st_key !== null ? t('extensions.consent.island') : hosts.length ? t('extensions.consent.hosts') : t('extensions.consent.offline')}</p>
      {/if}
    </div>
    {#if error}<p class="error small" role="alert">{error}</p>{/if}
    <div class="row">
      <button type="button" onclick={onclose}>{t('common.action.cancel')}</button>
      <button type="submit" class="primary" disabled={busy}>{t('extensions.consent.agree')}</button>
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 40; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; margin: 0; box-sizing: border-box; }
  h2 { margin: 0; font-size: var(--text-2xl); overflow-wrap: anywhere; }
  p { margin: 0; }
  ul { margin: 6px 0; padding-left: 20px; display: grid; gap: 4px; }
  .small { font-size: var(--text-sm); }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
