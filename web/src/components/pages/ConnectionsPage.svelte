<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { ApproveEndpoint, BackendKind, Connection, ProbeConnection, Probed, TrashTarget, UpdateConnection } from '../../lib/api/types';
  import ModelPicker from '../ui/ModelPicker.svelte';
  import AddConnectionDialog from './AddConnectionDialog.svelte';
  import { canSwitchStyle } from '../../lib/api/backends';
  import { ADMIN_FLAGS, capsSummary as summary, createBody, defaultModel, modelOptions, pickedModel } from '../../lib/connections/add';
  import { addressFor, preset, SERVICES } from '../../lib/connections/services';
  import { slots, t } from '../../lib/i18n/index.svelte';

  const CODES = { example: 'http://127.0.0.1:5001' } as const;
  const intro = $derived(slots('settings.connections.intro', ['example'], { example: '' }));

  const flags = $derived(slots('settings.connections.startForModels', ['flags'], { flags: '' }));

  let list = $state<Connection[]>([]);
  let url = $state('');
  /** The service picked from the list, or '' for any other server. */
  let service = $state('');
  let name = $state('');
  let model = $state('');
  let apiKey = $state('');
  let adminPassword = $state('');
  /** The connection whose key is being replaced, and the new key. */
  let keyFor = $state<number | null>(null);
  let newKey = $state('');
  /** The same for the password of KoboldCpp's admin calls. */
  let passwordFor = $state<number | null>(null);
  let newPassword = $state('');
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

  async function refresh(c: Connection) {
    try {
      await http.post(`/api/connections/${c.id}/refresh`, { op_id: newOpId() });
      await load();
    } catch (err) {
      app.toast(errText(err), 'error');
    }
  }

  async function switchModel(c: Connection, m: string) {
    const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, model: m };
    try {
      await http.post(`/api/connections/${c.id}/update`, body);
    } catch (err) {
      app.toast(errText(err), 'error');
    }
    await load();
  }

  /** The names of the other connections to the same server: they use its address and key too. */
  function sharing(c: Connection): string {
    return list.filter((o) => o.server_id === c.server_id && o.id !== c.id).map((o) => o.name).join(', ');
  }

  /** Saves a new key, or removes the stored one with ''. The server checks the connection with it first. */
  async function setKey(c: Connection, key: string) {
    if (key === '' && !await askConfirm(t('settings.connections.removeKeyConfirm', { name: [c.name, sharing(c)].filter(Boolean).join(', ') }))) return;
    const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, api_key: key };
    try {
      await http.post(`/api/connections/${c.id}/update`, body);
      keyFor = null;
      newKey = '';
      app.toast(key ? t('settings.connections.keySaved') : t('settings.connections.keyRemoved'));
    } catch (err) {
      // The server checks the connection with the change before saving it.
      app.toast(t(key ? 'settings.connections.keyNotSaved' : 'settings.connections.keyKept', { error: errText(err) }), 'error');
    }
    await load();
  }

  /** The same for the password of KoboldCpp's admin calls. */
  async function setPassword(c: Connection, password: string) {
    if (password === '' && !await askConfirm(t('settings.connections.removePasswordConfirm', { name: [c.name, sharing(c)].filter(Boolean).join(', ') }))) return;
    const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, admin_password: password };
    try {
      await http.post(`/api/connections/${c.id}/update`, body);
      passwordFor = null;
      newPassword = '';
      app.toast(password ? t('settings.connections.passwordSaved') : t('settings.connections.passwordRemoved'));
    } catch (err) {
      app.toast(errText(err), 'error');
    }
    await load();
  }

  /** Switches an OpenAI-compatible connection between text and chat completions. */
  async function setStyle(c: Connection, chat: boolean) {
    const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, kind: chat ? 'openai_chat' : 'openai' };
    try {
      await http.post(`/api/connections/${c.id}/update`, body);
    } catch (err) {
      app.toast(errText(err), 'error');
    }
    await load();
  }

  async function remove(c: Connection) {
    const body: TrashTarget = { op_id: newOpId(), kind: 'connection', id: c.id, base_rev: c.rev };
    try {
      await http.post('/api/trash/delete', body);
    } catch (err) {
      app.toast(errText(err), 'error');
    }
    await load();
  }
</script>

<div class="cn">
  <h1>{t('settings.index.page.connections')}</h1>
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

  <ul data-setting="connection connections.model connections.password connections.style">
    {#each list as c (c.id)}
      <li>
        <div class="main">
          <div><b>{c.name}</b>{#if chosen === c.id}<span class="tag">{t('settings.connections.usedForReplies')}</span>{/if}</div>
          <div class="muted small">{summary(c.caps)}</div>
          <code class="small">{c.base_url}</code>
          {#if c.caps.unchecked}<div class="small unchecked">{t('settings.connections.unchecked')}</div>{/if}
          {#if canSwitchStyle(c.caps)}
            <label class="small">
              <input type="checkbox" checked={c.kind === 'openai_chat'} onchange={(e) => setStyle(c, e.currentTarget.checked)} />
              {t('settings.connections.chatCompletions')}
            </label>
          {/if}
          <div class="small key">
            {#if keyFor === c.id}
              <form
                class="inline"
                onsubmit={(e) => {
                  e.preventDefault();
                  if (newKey.trim()) void setKey(c, newKey.trim());
                }}
              >
                <input type="password" bind:value={newKey} placeholder={t('settings.connections.newKey')} autocomplete="off" aria-label={t('settings.connections.newKeyFor', { name: c.name })} />
                <button disabled={!newKey.trim()}>{t('settings.connections.saveKey')}</button>
                <button type="button" onclick={() => ((keyFor = null), (newKey = ''))}>{t('common.action.cancel')}</button>
              </form>
            {:else if c.has_key}
              <span>{t('settings.connections.keySet')}</span>
              <button class="link" onclick={() => ((keyFor = c.id), (newKey = ''))}>{t('settings.connections.replace')}</button>
              <button class="link" onclick={() => setKey(c, '')}>{t('settings.connections.remove')}</button>
            {:else}
              <span class="muted">{t('settings.connections.noKey')}</span>
              <button class="link" onclick={() => ((keyFor = c.id), (newKey = ''))}>{t('settings.connections.addKey')}</button>
            {/if}
          </div>
          {#if c.caps.admin === 'off'}
            <div class="muted small">{#each flags as p, i (i)}{#if p.slot}<code>{ADMIN_FLAGS}</code>{:else}{p.text}{/if}{/each}</div>
          {:else if c.kind === 'koboldcpp' && (c.has_admin_password || c.caps.admin === 'locked')}
            <div class="small key">
              {#if passwordFor === c.id}
                <form
                  class="inline"
                  onsubmit={(e) => {
                    e.preventDefault();
                    if (newPassword) void setPassword(c, newPassword);
                  }}
                >
                  <input type="password" bind:value={newPassword} placeholder={t('settings.connections.password')} autocomplete="off" aria-label={t('settings.connections.newPassword', { name: c.name })} />
                  <button disabled={!newPassword}>{t('settings.connections.savePassword')}</button>
                  <button type="button" onclick={() => ((passwordFor = null), (newPassword = ''))}>{t('common.action.cancel')}</button>
                </form>
              {:else if c.has_admin_password}
                <span>{t('settings.connections.passwordSet')}</span>
                <button class="link" onclick={() => ((passwordFor = c.id), (newPassword = ''))}>{t('settings.connections.replace')}</button>
                <button class="link" onclick={() => setPassword(c, '')}>{t('settings.connections.removePassword')}</button>
              {:else}
                <span class="muted">{t('settings.connections.needsPassword')}</span>
                <button class="link" onclick={() => ((passwordFor = c.id), (newPassword = ''))}>{t('settings.connections.addPassword')}</button>
              {/if}
            </div>
          {/if}
          {#if sharing(c)}<div class="muted small">{t(canSwitchStyle(c.caps) ? 'settings.connections.sameServerStyle' : 'settings.connections.sameServer', { names: sharing(c) })}</div>{/if}
        </div>
        <div class="row">
          {const options = $derived(modelOptions(c.caps, pickedModel(c)))}
          {#if options.length > 12}
            <ModelPicker models={options} value={pickedModel(c)} label={t('settings.connections.modelFor', { name: c.name })} onpick={(m) => switchModel(c, m)} />
          {:else if options.length}
            <Select value={pickedModel(c)} label={t('settings.connections.modelFor', { name: c.name })} {options} onchange={(v) => switchModel(c, v)} />
          {/if}
          {#if chosen !== c.id}<button onclick={() => app.setUserSetting('connection', c.id)}>{t('settings.connections.useForReplies')}</button>{/if}
          <button onclick={() => refresh(c)}>{t('settings.connections.checkAgain')}</button>
          <button class="danger" onclick={() => remove(c)}>{t('settings.connections.remove')}</button>
        </div>
      </li>
    {:else}
      <li class="muted">{t('settings.connections.empty')}</li>
    {/each}
  </ul>
</div>

<style>
  .cn { padding: 16px; max-width: 720px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0 0 4px; font-size: var(--text-4xl); }
  form { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin: 12px 0; }
  form input { flex: 1; min-width: 220px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .error { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  ul { list-style: none; padding: 0; display: grid; gap: 6px; margin-top: 14px; }
  li { display: flex; gap: 10px; align-items: center; justify-content: space-between; background: var(--panel); border-radius: var(--radius-md); padding: 8px 10px; flex-wrap: wrap; }
  .main { display: grid; gap: 2px; min-width: 0; }
  .small { font-size: var(--text-sm); }
  .unchecked { color: var(--danger); }
  .key { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .inline { display: flex; gap: 6px; margin: 0; flex-wrap: wrap; }
  .link { background: none; border: none; color: var(--accent); cursor: pointer; padding: 0 2px; font-size: var(--text-sm); }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent); color: var(--bg); margin-left: 6px; }
</style>
