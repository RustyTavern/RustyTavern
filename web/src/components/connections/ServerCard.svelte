<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One connection: the address, key and API style of a server, and its
     profiles. A change to the server goes through its first profile and
     counts for all of them. -->
<script lang="ts">
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import { canSwitchStyle } from '../../lib/api/backends';
  import type { ApproveEndpoint, BackendService, Connection, DuplicateConnection, RemoveConnection, TrashTarget, UpdateConnection } from '../../lib/api/types';
  import { app, errText } from '../../lib/app.svelte';
  import { ADMIN_FLAGS, capsSummary as summary, modelNote } from '../../lib/connections/add';
  import { canPickService, SERVICES } from '../../lib/connections/services';
  import { joinsWith, namesOf, switching } from '../../lib/connections/servers';
  import { slots, t } from '../../lib/i18n/index.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import Select from '../ui/Select.svelte';
  import ModelSelect from './ModelSelect.svelte';

  interface Props {
    profiles: [Connection, ...Connection[]];
    /** Every profile of every server. */
    all: Connection[];
    /** The profile all chats use. */
    chosen: number | undefined;
    reload: () => Promise<void>;
    onopen: (profile: Connection) => void;
  }
  let { profiles, all, chosen, reload, onopen }: Props = $props();

  const id = $props.id();
  const first = $derived(profiles[0]);
  const names = $derived(namesOf(profiles));
  const switches = $derived(switching(profiles));
  const flags = $derived(slots('settings.connections.startForModels', ['flags'], { flags: '' }));

  /** What is being typed for the server. */
  let editing = $state<'address' | 'key' | 'password' | null>(null);
  let typed = $state('');
  let busy = $state(false);
  let error = $state('');
  /** An address the server needs approved before it will contact it. */
  let needsApproval = $state<string | null>(null);

  function edit(what: typeof editing, value = '') {
    editing = what;
    typed = value;
    error = '';
    needsApproval = null;
  }

  async function update(c: Connection, change: Omit<UpdateConnection, 'op_id' | 'base_rev'>): Promise<unknown> {
    const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, ...change };
    try {
      await http.post(`/api/connections/${c.id}/update`, body);
      return null;
    } catch (e) {
      return e;
    } finally {
      await reload();
    }
  }

  /** Runs a request and shows the list as it is afterwards. */
  async function run(request: () => Promise<unknown>) {
    try {
      await request();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
    await reload();
  }

  async function saveAddress() {
    busy = true;
    error = '';
    needsApproval = null;
    const e = await update(first, { url: typed.trim() });
    busy = false;
    if (e === null) {
      edit(null);
      app.toast(t('settings.connections.addressSaved'));
      return;
    }
    if (e instanceof ApiError && e.code === 'endpoint_not_approved') needsApproval = (e.details as { origin?: string } | undefined)?.origin ?? typed.trim();
    error = errText(e);
  }

  async function approve() {
    if (!needsApproval) return;
    const body: ApproveEndpoint = { op_id: newOpId(), url: needsApproval, all_users: false };
    try {
      await http.post('/api/endpoints/approve', body);
    } catch (e) {
      error = errText(e);
      return;
    }
    await saveAddress();
  }

  /** Saves a new key, or removes the stored one with ''. The server checks the connection with it first. */
  async function setKey(key: string) {
    if (key === '' && !(await askConfirm(t('settings.connections.removeKeyConfirm', { name: names })))) return;
    const e = await update(first, { api_key: key });
    if (e !== null) {
      app.toast(t(key ? 'settings.connections.keyNotSaved' : 'settings.connections.keyKept', { error: errText(e) }), 'error');
      return;
    }
    edit(null);
    app.toast(key ? t('settings.connections.keySaved') : t('settings.connections.keyRemoved'));
  }

  /** The same for the password of KoboldCpp's admin calls. */
  async function setPassword(password: string) {
    if (password === '' && !(await askConfirm(t('settings.connections.removePasswordConfirm', { name: names })))) return;
    const e = await update(first, { admin_password: password });
    if (e !== null) {
      app.toast(errText(e), 'error');
      return;
    }
    edit(null);
    app.toast(password ? t('settings.connections.passwordSaved') : t('settings.connections.passwordRemoved'));
  }

  /** Switches an OpenAI-compatible server between text and chat completions. */
  async function setStyle(box: HTMLInputElement) {
    const kind = box.checked ? 'openai_chat' : 'openai';
    const joins = joinsWith(all, first, kind);
    if (joins.length === 0 || (await askConfirm(t('settings.connections.joinConfirm', { names: namesOf(joins) }), { confirm: t('settings.connections.join') }))) {
      const e = await update(first, { kind });
      if (e !== null) app.toast(errText(e), 'error');
    }
    // What was not changed redraws nothing.
    box.checked = first.kind === 'openai_chat';
  }

  /** Changes which OpenAI-compatible service the server is used as, '' for none with rules of its own. */
  async function setService(service: BackendService | '') {
    // The server uses a service that only takes chats as one.
    const kind = service && !canSwitchStyle({ kind: first.kind, service }) ? 'openai_chat' : first.kind;
    const joins = joinsWith(all, first, kind, service || null);
    if (joins.length && !(await askConfirm(t('settings.connections.joinServiceConfirm', { names: namesOf(joins) }), { confirm: t('settings.connections.join') }))) return;
    const e = await update(first, { service });
    if (e !== null) app.toast(errText(e), 'error');
  }

  async function addProfile() {
    const name = await askText(t('settings.connections.newProfile'), { confirm: t('settings.connections.addProfile') });
    if (!name) return;
    const body: DuplicateConnection = { op_id: newOpId(), name, settings: false };
    await run(async () => onopen(await http.post<Connection>(`/api/connections/${first.id}/duplicate`, body)));
  }

  const switchModel = (c: Connection, model: string) => run(() => http.post(`/api/connections/${c.id}/update`, { op_id: newOpId(), base_rev: c.rev, model } satisfies UpdateConnection));
  const refresh = (c: Connection) => run(() => http.post(`/api/connections/${c.id}/refresh`, { op_id: newOpId() }));
  const remove = (c: Connection) => run(() => http.post('/api/trash/delete', { op_id: newOpId(), kind: 'connection', id: c.id, base_rev: c.rev } satisfies TrashTarget));

  async function removeAll() {
    // The ones named in the question, also when the list changes meanwhile.
    const body: RemoveConnection = { op_id: newOpId(), profiles: profiles.map((c) => ({ id: c.id, base_rev: c.rev })) };
    const path = `/api/connections/${first.id}/remove`;
    if (!(await askConfirm(t('settings.connections.removeServerConfirm', { address: first.base_url, names }), { confirm: t('settings.connections.remove') }))) return;
    await run(() => http.post(path, body));
  }
</script>

<section class="server" aria-labelledby="{id}-address">
  <div class="row">
    <h2 id="{id}-address">{first.base_url}</h2>
    {#if editing !== 'address'}<button class="link" onclick={() => edit('address')}>{t('settings.connections.changeAddress')}</button>{/if}
  </div>
  {#if editing === 'address'}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void saveAddress();
      }}
    >
      <input type="url" required bind:value={typed} placeholder={first.base_url} aria-label={t('settings.connections.newAddress')} aria-describedby="{id}-about" />
      <button disabled={busy || !typed.trim()}>{busy ? t('settings.connections.checking') : t('settings.connections.saveAddress')}</button>
      <button type="button" onclick={() => edit(null)}>{t('common.action.cancel')}</button>
    </form>
    <p class="muted small" id="{id}-about">{t('settings.connections.addressAbout')}{#if first.kind === 'koboldcpp'}{' '}{t('settings.connections.addressKobold')}{/if}</p>
    {#if error}
      <p class="error row" role="alert">
        {error}
        {#if needsApproval}<button class="primary" disabled={busy} onclick={approve}>{t('settings.connections.approve', { origin: needsApproval })}</button>{/if}
      </p>
    {/if}
  {/if}

  <div class="small key">
    {#if editing === 'key'}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          if (typed.trim()) void setKey(typed.trim());
        }}
      >
        <input type="password" bind:value={typed} placeholder={t('settings.connections.newKey')} autocomplete="off" aria-label={t('settings.connections.newKeyFor', { name: names })} />
        <button disabled={!typed.trim()}>{t('settings.connections.saveKey')}</button>
        <button type="button" onclick={() => edit(null)}>{t('common.action.cancel')}</button>
      </form>
    {:else if first.has_key}
      <span>{t('settings.connections.keySet')}</span>
      <button class="link" onclick={() => edit('key')}>{t('settings.connections.replace')}</button>
      <button class="link" onclick={() => setKey('')}>{t('settings.connections.remove')}</button>
    {:else}
      <span class="muted">{t('settings.connections.noKey')}</span>
      <button class="link" onclick={() => edit('key')}>{t('settings.connections.addKey')}</button>
    {/if}
  </div>
  {#if first.caps.admin === 'off'}
    <p class="muted small">{#each flags as p, i (i)}{#if p.slot}<code>{ADMIN_FLAGS}</code>{:else}{p.text}{/if}{/each}</p>
  {:else if first.kind === 'koboldcpp' && (first.has_admin_password || first.caps.admin === 'locked')}
    <div class="small key">
      {#if editing === 'password'}
        <form
          onsubmit={(e) => {
            e.preventDefault();
            if (typed) void setPassword(typed);
          }}
        >
          <input type="password" bind:value={typed} placeholder={t('settings.connections.password')} autocomplete="off" aria-label={t('settings.connections.newPassword', { name: names })} />
          <button disabled={!typed}>{t('settings.connections.savePassword')}</button>
          <button type="button" onclick={() => edit(null)}>{t('common.action.cancel')}</button>
        </form>
      {:else if first.has_admin_password}
        <span>{t('settings.connections.passwordSet')}</span>
        <button class="link" onclick={() => edit('password')}>{t('settings.connections.replace')}</button>
        <button class="link" onclick={() => setPassword('')}>{t('settings.connections.removePassword')}</button>
      {:else}
        <span class="muted">{t('settings.connections.needsPassword')}</span>
        <button class="link" onclick={() => edit('password')}>{t('settings.connections.addPassword')}</button>
      {/if}
    </div>
  {/if}
  {#if canPickService(first)}
    <div class="small key">
      <span>{t('settings.connections.service')}</span>
      <Select
        value={first.caps.service ?? ''}
        label={t('settings.connections.serviceAt', { address: first.base_url })}
        options={[{ value: '', label: t('settings.connections.plainService') }, ...SERVICES.flatMap((s) => (s.service ? [{ value: s.service, label: s.name }] : []))]}
        onchange={(s) => void setService(s as BackendService | '')}
      />
    </div>
  {/if}
  {#if canSwitchStyle(first.caps)}
    <label class="small">
      <input type="checkbox" checked={first.kind === 'openai_chat'} onchange={(e) => void setStyle(e.currentTarget)} />
      {t('settings.connections.chatCompletions')}
    </label>
  {/if}

  <h3 id="{id}-profiles">{t('settings.connections.profiles')}</h3>
  <ul aria-labelledby="{id}-profiles">
    {#each profiles as c (c.id)}
      <li>
        <div class="main">
          <div><b>{c.name}</b>{#if chosen === c.id}<span class="tag">{t('settings.connections.usedForReplies')}</span>{/if}</div>
          <div class="muted small">{summary(c.caps)}</div>
          {#if c.caps.unchecked}<div class="small unchecked">{t('settings.connections.unchecked')}</div>{/if}
          {#if modelNote(c.caps)}<div class="small unchecked">{modelNote(c.caps)}</div>{/if}
        </div>
        <div class="row">
          <ModelSelect profile={c} label={t('settings.connections.modelFor', { name: c.name })} onpick={(m) => void switchModel(c, m)} />
          {#if chosen !== c.id}<button onclick={() => app.setUserSetting('connection', c.id)}>{t('settings.connections.useForReplies')}</button>{/if}
          <button data-profile={c.id} aria-label={t('settings.connections.editNamed', { name: c.name })} onclick={() => onopen(c)}>{t('common.action.edit')}</button>
          <button onclick={() => refresh(c)}>{t('settings.connections.checkAgain')}</button>
          <button class="danger" onclick={() => remove(c)}>{t('settings.connections.remove')}</button>
        </div>
      </li>
    {/each}
  </ul>
  {#if switches}<p class="small" role="note">{t('settings.connections.switching', switches)}</p>{/if}
  <div class="row">
    <button onclick={addProfile}>{t('settings.connections.addProfile')}</button>
    {#if profiles.length > 1}<button class="danger" onclick={removeAll}>{t('settings.connections.removeServer')}</button>{/if}
  </div>
</section>

<style>
  .server { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; padding: 12px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  h2 { margin: 0; font-size: var(--text-base); font-family: var(--mono); overflow-wrap: anywhere; }
  h3 { margin: 4px 0 0; font-size: var(--text-md); }
  p { margin: 0; }
  form { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; margin: 0; }
  form input { flex: 1; min-width: min(220px, 100%); }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  li { display: flex; gap: 10px; align-items: center; justify-content: space-between; background: var(--panel-2); border-radius: var(--radius-md); padding: 8px 10px; flex-wrap: wrap; }
  .main { display: grid; gap: 2px; min-width: 0; }
  .small { font-size: var(--text-sm); }
  .unchecked { color: var(--danger); }
  .key { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .link { background: none; border: none; color: var(--accent); cursor: pointer; padding: 0 2px; font-size: var(--text-sm); }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent); color: var(--bg); margin-left: 6px; }
</style>
