<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Image archive (LIB-13), for admins: old card images that no current
     card, persona or waiting update uses can be moved into the archive as
     compressed copies, and put back. Archived images keep their URLs and
     still load, so nothing in the app breaks. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId, qs } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';
  import { around, fmt, t } from '../../lib/i18n/index.svelte';
  import { closable } from '../../lib/ui/back.svelte';

  interface Totals {
    images: number;
    bytes: number;
    archived_bytes: number;
  }
  interface Status {
    candidates: { images: number; bytes: number };
    archived: Totals;
  }

  let days = $state(90);
  let minKb = $state(0);
  let character = $state<number | null>(null);
  let status = $state<Status | null>(null);
  let error = $state('');
  let busy = $state(false);
  let confirming = $state<'run' | 'restore' | null>(null);

  const limits = () => ({
    older_than_days: days > 0 ? days : undefined,
    min_bytes: minKb > 0 ? Math.round(minKb * 1024) : undefined,
    character_id: character ?? undefined,
  });

  async function load() {
    try {
      status = await http.get<Status>('/api/archive' + qs(limits()));
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  // Debounced so typing a number does not send a request per key.
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    void [days, minKb, character];
    clearTimeout(timer);
    timer = setTimeout(load, 250);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    void library.ensure().catch(() => undefined);
  });

  function size(bytes: number): string {
    if (bytes < 1024 * 1024) return t('tags.archive.kb', { n: Math.max(0, Math.round(bytes / 1024)) });
    if (bytes < 1024 ** 3) return t('tags.archive.mb', { n: fmt.number(bytes / 1024 ** 2, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) });
    return t('tags.archive.gb', { n: fmt.number(bytes / 1024 ** 3, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) });
  }
  const images = (n: number) => t('tags.archive.images', { count: n });

  async function run() {
    busy = true;
    try {
      const r = await http.post<Totals>('/api/archive/run', { op_id: newOpId(), ...limits() });
      app.toast(
        r.images
          ? t('tags.archive.archived', { images: images(r.images), size: size(r.bytes), stored: size(r.archived_bytes) })
          : t('tags.archive.nothing'),
      );
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
      confirming = null;
      await load();
    }
  }

  async function restore() {
    busy = true;
    try {
      const r = await http.post<{ images: number; damaged: string[] }>('/api/archive/restore', { op_id: newOpId(), character_id: character ?? undefined });
      if (r.damaged.length) app.toast(t('tags.archive.damaged', { images: images(r.images), damaged: images(r.damaged.length) }), 'error');
      else app.toast(r.images ? t('tags.archive.restored', { images: images(r.images) }) : t('tags.archive.nothingArchived'));
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
      confirming = null;
      await load();
    }
  }

  const sorted = $derived([...library.characters].sort((a, b) => a.name.localeCompare(b.name)));
  // The chosen character's name, or null for all characters.
  const whose = $derived(character === null ? null : (library.byId(character)?.name ?? t('tags.archive.thisCharacter')));
  const replaced = $derived(around('tags.archive.replaced', 'days', { days: '' }));
  const minSize = $derived(around('tags.archive.minSize', 'size', { size: '' }));
</script>

<section data-setting="archive">
  <h2>{t('tags.archive.title')}</h2>
  <p class="muted">
    {t('tags.archive.about')}
  </p>
  <div class="row">
    <label>{replaced[0]}<input type="number" min="0" step="1" bind:value={days} aria-label={t('tags.archive.replacedLabel')} />{replaced[1]}</label>
    <label>{minSize[0]}<input type="number" min="0" step="1" bind:value={minKb} aria-label={t('tags.archive.minSizeLabel')} />{minSize[1]}</label>
  </div>
  <label>
    {t('tags.archive.character')}
    <Select
      value={character === null ? '' : String(character)}
      options={[{ value: '', label: t('tags.archive.all') }, ...sorted.map((c) => ({ value: String(c.id), label: `${c.name}${c.creator ? ` (${c.creator})` : ''}` }))]}
      onchange={(v) => (character = v ? Number(v) : null)}
    />
  </label>

  {#if error}
    <p class="error">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
  {:else if status}
    <p>
      {#if status.candidates.images}
        {whose === null
          ? t('tags.archive.canArchive', { images: images(status.candidates.images), size: size(status.candidates.bytes) })
          : t('tags.archive.canArchiveOf', { images: images(status.candidates.images), name: whose, size: size(status.candidates.bytes) })}
      {:else}
        {whose === null ? t('tags.archive.nothing') : t('tags.archive.nothingOf', { name: whose })}
      {/if}
      <span class="muted">{t('tags.archive.inArchive', { images: images(status.archived.images), size: size(status.archived.bytes), stored: size(status.archived.archived_bytes) })}</span>
    </p>
    {#if confirming}
      <div class="confirm" role="alertdialog" aria-label={t('tags.archive.confirm')} {@attach closable(() => (confirming = null))}>
        <p>
          {#if confirming === 'run'}
            {whose === null
              ? t('tags.archive.confirmRun', { count: status.candidates.images, images: images(status.candidates.images) })
              : t('tags.archive.confirmRunOf', { count: status.candidates.images, images: images(status.candidates.images), name: whose })}
          {:else}
            {whose === null ? t('tags.archive.confirmRestore') : t('tags.archive.confirmRestoreOf', { name: whose })}
          {/if}
        </p>
        <div class="row">
          <button class="primary" disabled={busy} onclick={confirming === 'run' ? run : restore}>
            {busy ? t('tags.archive.working') : confirming === 'run' ? t('tags.archive.run') : t('tags.archive.putBack')}
          </button>
          <button disabled={busy} onclick={() => (confirming = null)}>{t('common.action.cancel')}</button>
        </div>
      </div>
    {:else}
      <div class="row">
        <button disabled={!status.candidates.images} onclick={() => (confirming = 'run')}>{t('tags.archive.runCount', { images: images(status.candidates.images) })}</button>
        <button disabled={!status.archived.images} onclick={() => (confirming = 'restore')}>{whose === null ? t('tags.archive.putBackAll') : t('tags.archive.putBackAllOf', { name: whose })}</button>
      </div>
    {/if}
  {:else}
    <p class="muted">{t('tags.looking')}</p>
  {/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  input[type='number'] { width: 72px; }
  :global(.select) { max-width: 100%; }
  .confirm { display: grid; gap: 6px; border: 1px solid var(--accent); border-radius: var(--radius); padding: 8px 10px; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
  .error { color: var(--danger); }
</style>
