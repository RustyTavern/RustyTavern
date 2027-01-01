<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The connections with their profiles, a form that adds one, and the page
     of the profile that was opened. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { onMount, tick } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { ApproveEndpoint, BackendKind, Connection, ProbeConnection, Probed } from '../../lib/api/types';
  import ProfilePage from '../connections/ProfilePage.svelte';
  import ServerCard from '../connections/ServerCard.svelte';
  import AddConnectionDialog from './AddConnectionDialog.svelte';
  import { createBody, defaultModel } from '../../lib/connections/add';
  import { byServer } from '../../lib/connections/servers';
  import { addressFor, preset, SERVICES } from '../../lib/connections/services';
  import { slots, t } from '../../lib/i18n/index.svelte';

  const CODES = { example: 'http://127.0.0.1:5001' } as const;
  const intro = $derived(slots('settings.connections.intro', ['example'], { example: '' }));

  let list = $state<Connection[]>([]);
  /** The profile whose page is shown instead of the list. */
  let opened = $state.raw<Connection | null>(null);
  let page: HTMLElement | undefined = $state();
  let url = $state('');
  /** The service picked from the list, or '' for any other server. */
  let service = $state('');
  let name = $state('');
  let model = $state('');
  let apiKey = $state('');
  let adminPassword = $state('');
  let probed = $state<Probed | null>(null);
  let error = $state('');
  /** An address the server needs approved before it will contact it. */
  let needsApproval = $state<string | null>(null);
  let busy = $state(false);
  let urlInput: HTMLInputElement | undefined = $state();

  const chosen = $derived(app.userSettings['connection']?.value as number | undefined);

  async function load() {
    try {
      list = await http.get<Connection[]>('/api/connections');
    } catch (e) {
      error = errText(e);
    }
  }
  onMount(load);

  function fail(e: unknown) {
    if (e instanceof ApiError && e.code === 'endpoint_not_approved') {
      needsApproval = (e.details as { origin?: string } | undefined)?.origin ?? url;
    }
    error = e instanceof ApiError ? e.message : errText(e);
  }

  /** For OpenAI-compatible services: the API style to use, or null to let the server detect it. */
  let kindHint = $state<BackendKind | null>(null);

  function pickService(id: string) {
    url = addressFor(preset(id), preset(service), url);
    service = id;
  }

  async function probe(e?: SubmitEvent) {
    e?.preventDefault();
    // A new check starts over. Checking again as the other API style keeps the
    // open dialog, and its focus, until the answer replaces what it shows.
    if (e) {
      kindHint = null;
      probed = null;
      adminPassword = '';
    }
    busy = true;
    error = '';
    needsApproval = null;
    try {
      const body: ProbeConnection = { url };
      if (apiKey.trim()) body.api_key = apiKey.trim();
      if (adminPassword) body.admin_password = adminPassword;
      const picked = preset(service);
      const kind = kindHint ?? picked?.kind;
      if (kind) body.kind = kind;
      if (picked?.service) body.service = picked.service;
      probed = await http.post<Probed>('/api/connections/probe', body);
      model = defaultModel(probed.caps);
    } catch (err) {
      fail(err);
    } finally {
      busy = false;
    }
  }

  async function approve() {
    if (!needsApproval) return;
    const body: ApproveEndpoint = { op_id: newOpId(), url: needsApproval, all_users: false };
    try {
      await http.post('/api/endpoints/approve', body);
      await probe();
    } catch (err) {
      error = err instanceof ApiError ? err.message : errText(err);
    }
  }

  async function add() {
    busy = true;
    error = '';
    const body = createBody(newOpId(), { url, name, model, apiKey, adminPassword }, probed);
    try {
      const c = await http.post<Connection>('/api/connections', body);
      if (list.length === 0 || chosen === undefined) await app.setUserSetting('connection', c.id);
      url = '';
      service = '';
      name = '';
      apiKey = '';
      adminPassword = '';
      kindHint = null;
      probed = null;
      await load();
      app.toast(t('settings.connections.added', { name: c.name }));
    } catch (err) {
      fail(err);
      // The Approve button is on the page, behind the dialog.
      if (needsApproval) probed = null;
    } finally {
      busy = false;
    }
  }

  /** Cancel keeps the address and key so the server can be checked again. */
  function cancelAdd() {
    probed = null;
    name = '';
    adminPassword = '';
    error = '';
  }

  async function open(c: Connection) {
    // The button that had the focus goes away with the list.
    opened = c;
    await tick();
    page?.scrollIntoView({ block: 'start' });
    page?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true });
  }

  async function back() {
    const was = opened?.id;
    opened = null;
    await load();
    await tick();
    (page?.querySelector<HTMLElement>(`[data-profile="${was}"]`) ?? page?.querySelector<HTMLElement>('h1'))?.focus();
  }
</script>

<div class="cn" bind:this={page}>
{#if opened}
  {#key opened.id}<ProfilePage {opened} onback={() => void back()} onopen={(c) => void open(c)} />{/key}
{:else}
  <h1 tabindex="-1">{t('settings.index.page.connections')}</h1>
  <p class="muted">
    {#each intro as p, i (i)}{#if p.slot}<code>{CODES[p.slot]}</code>{:else}{p.text}{/if}{/each}
  </p>

  <form onsubmit={probe} data-setting="connections.service connections.address connections.key">
    <Select
      class="service"
      value={service}
      label={t('settings.connections.service')}
      options={[{ value: '', label: t('settings.connections.otherService') }, ...SERVICES.map((s) => ({ value: s.id, label: s.name }))]}
      onchange={pickService}
    />
    <input bind:this={urlInput} type="url" placeholder={preset(service)?.example ?? CODES.example} bind:value={url} required aria-label={t('settings.connections.address')} />
    <input type="password" placeholder={t('settings.connections.keyPlaceholder')} bind:value={apiKey} autocomplete="off" aria-label={t('settings.connections.apiKey')} />
    <button disabled={busy}>{busy && !probed ? t('settings.connections.checking') : t('settings.connections.check')}</button>
  </form>
  <p class="muted small">{t('settings.connections.keysStored')}</p>
  {#if error && !probed}
    <p class="error" role="alert">
      {error}
      {#if needsApproval}<button class="primary" onclick={approve}>{t('settings.connections.approve', { origin: needsApproval })}</button>{/if}
    </p>
  {/if}
  {#if probed}
    <AddConnectionDialog
      {probed}
      bind:model
      bind:name
      bind:password={adminPassword}
      {busy}
      {error}
      onadd={add}
      onclose={cancelAdd}
      onpassword={() => void probe()}
      returnFocus={() => urlInput}
      onstyle={(k) => {
        kindHint = k;
        void probe();
      }}
    />
  {/if}

  <div class="servers" data-setting="connection connections.profiles connections.model connections.password connections.style">
    {#each byServer(list) as profiles (profiles[0].server_id)}
      <ServerCard {profiles} all={list} {chosen} reload={load} onopen={open} />
    {:else}
      <p class="muted">{t('settings.connections.empty')}</p>
    {/each}
  </div>
{/if}
</div>

<style>
  .cn { padding: 16px; max-width: 720px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0 0 4px; font-size: var(--text-4xl); }
  form { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin: 12px 0; }
  form input { flex: 1; min-width: 220px; }
  .error { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .small { font-size: var(--text-sm); }
  .servers { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; margin-top: 14px; }
</style>
