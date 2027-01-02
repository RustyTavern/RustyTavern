<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId, qs } from '../../lib/api/http';
  import type { ApproveEndpoint, CopyFound, CopyStatus, ReceiveCopy } from '../../lib/api/types';
  import { contents, isRunning } from '../../lib/devices/copyLink';
  import { t } from '../../lib/i18n/index.svelte';
  import { bytes } from '../../lib/ui/size';

  let link = $state('');
  let found = $state<CopyFound | null>(null);
  let needsApproval = $state('');
  let error = $state('');
  let checking = $state(false);
  let sending = $state<'' | 'link' | 'file'>('');
  /** The copy coming in, or the one that ended while this page was open. */
  let status = $state<CopyStatus | null>(null);
  let picker: HTMLInputElement | undefined = $state();

  const running = $derived(isRunning(status));
  // A retry after a lost answer must be the same request, another link or
  // file a new one.
  let op = newOpId();

  function forget() {
    found = null;
    needsApproval = '';
    error = '';
    op = newOpId();
  }

  function fail(e: unknown) {
    needsApproval = e instanceof ApiError && e.code === 'endpoint_not_approved' ? String(e.details?.origin ?? '') : '';
    error = needsApproval ? '' : errText(e);
  }

  // The work goes on without this page; it only looks how far it is.
  $effect(() => {
    if (!running) return;
    const timer = setInterval(() => void look(), 700);
    return () => clearInterval(timer);
  });

  async function look() {
    try {
      const now = await http.get<CopyStatus | null>('/api/copy/status');
      // The server restarted, and the copy with it.
      if (now === null && running) error = t('copy.receive.failed');
      status = now;
    } catch {
      // Offline for a moment: the next look tells.
    }
  }

  onMount(async () => {
    await look();
    if (!running) status = null;
  });

  async function check(e?: SubmitEvent) {
    e?.preventDefault();
    forget();
    status = null;
    checking = true;
    try {
      found = await http.post<CopyFound>('/api/copy/check', { link });
    } catch (err) {
      fail(err);
    } finally {
      checking = false;
    }
  }

  async function approve() {
    const body: ApproveEndpoint = { op_id: newOpId(), url: needsApproval, all_users: false };
    try {
      await http.post('/api/endpoints/approve', body);
      await check();
    } catch (err) {
      fail(err);
    }
  }

  async function begin(kind: 'link' | 'file', send: () => Promise<CopyStatus>) {
    error = '';
    status = null;
    sending = kind;
    try {
      status = await send();
    } catch (err) {
      fail(err);
    } finally {
      sending = '';
    }
  }

  function receive() {
    const body: ReceiveCopy = { op_id: op, link };
    void begin('link', () => http.post<CopyStatus>('/api/copy/receive', body));
  }

  function upload(files: FileList | null) {
    const file = files?.[0];
    if (!file) return;
    link = '';
    forget();
    void begin('file', () => http.upload<CopyStatus>('/api/copy/import' + qs({ op_id: op }), file));
  }

  async function stop() {
    try {
      status = await http.post<CopyStatus | null>('/api/copy/stop', {});
    } catch (err) {
      fail(err);
    }
  }

  const progress = $derived.by(() => {
    if (status?.phase === 'reading') return t('copy.receive.reading');
    if (status?.phase === 'saving') return t('copy.receive.saving');
    if (!status?.total) return t('copy.receive.downloadingStart');
    // The total is an estimate, so it never shows less than what is here.
    return t('copy.receive.downloading', { received: bytes(status.received), total: bytes(Math.max(status.total, status.received)) });
  });
  const r = $derived(status?.report);
  const failure = $derived(status?.error ? new ApiError(0, status.error).message : '');
</script>

<section class="panel" data-setting="copy.receive">
  <h2>{t('copy.receive.title')}</h2>
  <p class="muted">{t('copy.receive.about')}</p>

  <form class="row" onsubmit={check}>
    <label class="link">{t('copy.receive.link')} <input type="text" autocomplete="off" autocapitalize="off" spellcheck="false" bind:value={link} oninput={forget} disabled={running} /></label>
    <button disabled={!link.trim() || checking || running}>{checking ? t('copy.receive.checking') : t('copy.receive.check')}</button>
  </form>
  {#if needsApproval}
    <div class="row"><button class="primary" onclick={approve}>{t('copy.receive.approve', { origin: needsApproval })}</button></div>
  {/if}
  {#if found}
    <p>{t('copy.receive.found', { origin: found.origin, size: bytes(found.size.bytes), contents: contents(found.size) })}</p>
    <div class="row"><button class="primary" onclick={receive} disabled={running || sending !== ''}>{t('copy.receive.start')}</button></div>
  {/if}

  <div class="row">
    <span>{t('copy.receive.file')}</span>
    <button onclick={() => picker?.click()} disabled={running || sending !== ''}>{t('copy.receive.pickFile')}</button>
    <input
      bind:this={picker}
      type="file"
      accept=".zip,application/zip"
      hidden
      onchange={(e) => {
        upload(e.currentTarget.files);
        // The same file can be picked again after a failure.
        e.currentTarget.value = '';
      }}
    />
  </div>

  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div role="status">
    {#if sending === 'file'}
      <p>{t('copy.receive.uploading')}</p>
    {:else if running}
      <div class="row">
        <span>{progress}</span>
        {#if status?.phase !== 'saving'}<button onclick={stop}>{t('copy.receive.stop')}</button>{/if}
      </div>
    {:else if status?.phase === 'stopped'}
      <p>{t('copy.receive.stopped')}</p>
    {:else if status?.phase === 'failed'}
      <p class="error">{t('copy.receive.failed')} {failure}</p>
    {:else if r}
      <p><b>{t('copy.receive.done')}</b> {contents(r) ? t('copy.receive.added', { contents: contents(r) }) : t('copy.receive.nothing')}</p>
      {#if r.different}<p>{t('copy.receive.different', { count: r.different })}</p>{/if}
      {#if r.in_trash}<p>{t('copy.receive.inTrash', { count: r.in_trash })}</p>{/if}
      {#if r.missing_images}<p>{t('copy.receive.missingImages', { count: r.missing_images })}</p>{/if}
      {#if r.missing_files}<p>{t('copy.receive.missingFiles', { count: r.missing_files })}</p>{/if}
    {/if}
  </div>
</section>

<style>
  .panel { display: grid; gap: 10px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; min-width: 0; }
  h2 { margin: 0; font-size: var(--text-base); }
  p { margin: 0; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: end; }
  div.row { align-items: center; }
  .link { flex: 1; min-width: 200px; display: grid; gap: 4px; font-size: var(--text-md); color: var(--muted); }
  .link input { color: var(--text); }
</style>
