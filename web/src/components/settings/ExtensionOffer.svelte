<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- An extension from the catalog or an address, before it is installed:
     what it may do, and what an update adds. Installs what is on screen. -->
<script lang="ts">
  import { errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { ApproveEndpoint, Extension, ExtensionFrom, ExtensionOffer, InstallExtensionOffer, LookAtExtension } from '../../lib/api/types';
  import { permissionText } from '../../lib/ext/permissions';
  import { t } from '../../lib/i18n/index.svelte';
  import { modal } from '../../lib/ui/modal.svelte';
  import ExtensionEffects from './ExtensionEffects.svelte';

  interface Props {
    from: ExtensionFrom;
    /** Known already for a catalog entry; an address is looked at first. */
    known?: ExtensionOffer;
    installed: Extension[];
    ondone: (e: Extension) => void;
    onclose: () => void;
  }
  let { from, known, installed, ondone, onclose }: Props = $props();

  // The dialog is opened anew for each extension, so the first value is right.
  // svelte-ignore state_referenced_locally
  let offer = $state.raw<ExtensionOffer | null>(known ?? null);
  let busy = $state(false);
  let error = $state('');
  /** An address on the local network that has to be allowed first. */
  let needsApproval = $state<string | null>(null);
  /** The operation being retried; a changed offer is a new one. */
  let op = newOpId();

  const old = $derived(offer ? installed.find((x) => x.id === offer!.id) : undefined);
  const sameSource = $derived(!!old?.source && ('url' in from ? old.source.url !== null : old.source.url === null));
  const update = $derived(sameSource && old!.version !== offer?.version);
  const adds = $derived(old && offer ? offer.needs.filter((n) => !old.needs.includes(n)) : []);

  const everyText = (minutes: number) => (minutes % 60 === 0 ? t('extensions.offer.everyHours', { count: minutes / 60 }) : t('extensions.offer.everyMinutes', { count: minutes }));

  async function run(what: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = '';
    needsApproval = null;
    try {
      await what();
    } catch (e) {
      error = errText(e);
      if (e instanceof ApiError && e.code === 'endpoint_not_approved') {
        needsApproval = (e.details as { origin?: string } | undefined)?.origin ?? null;
      }
    } finally {
      busy = false;
    }
  }

  async function fetchOffer() {
    const body: LookAtExtension = { from };
    offer = await http.post<ExtensionOffer>('/api/extension-offers', body);
    op = newOpId();
  }
  const look = () => run(fetchOffer);

  const install = () =>
    run(async () => {
      if (!offer) return fetchOffer();
      const body: InstallExtensionOffer = { op_id: op, from, pin: offer.pin, base_rev: old?.rev ?? 0 };
      try {
        ondone(await http.post<Extension>('/api/extension-offers/install', body));
      } catch (e) {
        if (!(e instanceof ApiError && e.code === 'conflict')) throw e;
        // Someone installed it meanwhile, or it changed at its source.
        await fetchOffer();
        error = t('extensions.offer.changed');
      }
    });

  const approve = (url: string) =>
    run(async () => {
      const body: ApproveEndpoint = { op_id: newOpId(), url, all_users: false };
      await http.post('/api/endpoints/approve', body);
      await fetchOffer();
    });

  // What a catalog list shows has no notes on what changed since the
  // installed version, so an installed one is looked at again.
  // svelte-ignore state_referenced_locally
  if (!known || installed.some((x) => x.id === known.id)) void look();
</script>

<div class="modal" role="dialog" aria-modal="true" aria-labelledby="eo-title" {@attach modal(onclose)}>
  <form
    class="dialog"
    onsubmit={(ev) => {
      ev.preventDefault();
      void install();
    }}
  >
    {#if offer}
      <h2 id="eo-title">
        {#if !old}{t('extensions.offer.install', { name: offer.name })}
        {:else if update}{t('extensions.offer.update', { name: offer.name, version: offer.version })}
        {:else}{t('extensions.offer.replace', { name: old.name, from: old.version, to: offer.version })}{/if}
      </h2>
      <p class="muted small">
        {offer.author ? t('extensions.versionBy', { version: offer.version, author: offer.author }) : t('extensions.version', { version: offer.version })}
        · {offer.site ? t('extensions.offer.from', { site: offer.site }) : t('extensions.offer.included')}
        {#if offer.page}· <a href={offer.page} target="_blank" rel="noopener noreferrer">{t('extensions.offer.page')}</a>{/if}
      </p>
      {#if offer.description}<p class="about">{offer.description}</p>{/if}
      <ExtensionEffects needs={offer.needs} />
      {#if offer.full_access}
        <p class="error">{t('extensions.consent.full')}</p>
      {:else if offer.needs.length}
        <div>
          <p>{t('extensions.consent.intro')}</p>
          <ul>{#each offer.needs as p (p)}<li>{permissionText(p, offer.needs)}</li>{/each}</ul>
        </div>
      {:else}
        <p>{t('extensions.needsNothing')}</p>
      {/if}
      {#if offer.every_minutes !== null}<p>{everyText(offer.every_minutes)}</p>{/if}
      {#if !old}
        <p class="muted small">{t('extensions.offer.after')}</p>
      {:else}
        {#if update}
          <section aria-labelledby="eo-changes">
            <h3 id="eo-changes">{t('extensions.offer.changes')}</h3>
            {#each offer.changes as c (c.version)}
              <h4>{t('extensions.version', { version: c.version })}</h4>
              <p class="notes">{c.text}</p>
            {:else}
              <p class="muted small">{busy ? t('common.state.loading') : t('extensions.offer.noNotes')}</p>
            {/each}
          </section>
        {/if}
        {#if adds.length}
          <div class="note" data-testid="offer-adds">
            <p>{t('extensions.offer.adds')}</p>
            <ul>{#each adds as p (p)}<li>{permissionText(p, offer.needs)}</li>{/each}</ul>
          </div>
        {:else}
          <p class="muted small">{t('extensions.offer.noAdds')}</p>
        {/if}
        <p class="muted small">{sameSource ? t('extensions.offer.kept') : t('extensions.offer.otherSource')}</p>
      {/if}
    {:else}
      <h2 id="eo-title">{t('extensions.install.address')}</h2>
      {#if busy}<p class="muted" role="status">{t('common.state.loading')}</p>{/if}
    {/if}
    {#if error}<p class="error small" role="alert">{error}</p>{/if}
    <div class="row">
      <button type="button" onclick={onclose}>{t('common.action.cancel')}</button>
      {#if needsApproval}
        {const origin = $derived(needsApproval)}
        <button type="button" class="primary" disabled={busy} onclick={() => approve(origin)}>{t('extensions.offer.allowSite', { origin })}</button>
      {:else if offer}
        <button type="submit" class="primary" disabled={busy}>
          {!old ? t('extensions.offer.installButton') : update ? t('extensions.offer.updateButton') : t('extensions.offer.replaceButton')}
        </button>
      {/if}
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 40; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; margin: 0; box-sizing: border-box; }
  h2 { margin: 0; font-size: var(--text-2xl); overflow-wrap: anywhere; }
  p { margin: 0; }
  ul { margin: 6px 0; padding-left: 20px; display: grid; gap: 4px; }
  h3, h4 { margin: 0; font-size: var(--text-md); }
  h4 { margin-top: 6px; font-size: var(--text-sm); }
  .about { overflow-wrap: anywhere; }
  .notes { white-space: pre-wrap; overflow-wrap: anywhere; font-size: var(--text-sm); }
  .small { font-size: var(--text-sm); }
  .note { padding: 8px 10px; border: 1px solid var(--accent); border-radius: var(--radius-md); background: var(--bg-2); }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
