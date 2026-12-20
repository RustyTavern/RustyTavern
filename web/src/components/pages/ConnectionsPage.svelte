<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { ApproveEndpoint, BackendKind, Caps, Connection, CreateConnection, ProbeConnection, Probed, TrashTarget, UpdateConnection } from '../../lib/api/types';
  import ModelPicker from '../ui/ModelPicker.svelte';
  import { BACKEND_NAMES, isOpenAiFamily } from '../../lib/api/backends';

  let list = $state<Connection[]>([]);
  let url = $state('');
  let name = $state('');
  let model = $state('');
  let apiKey = $state('');
  /** The connection whose key is being replaced, and the new key. */
  let keyFor = $state<number | null>(null);
  let newKey = $state('');
  let probed = $state<Probed | null>(null);
  let error = $state('');
  /** An address the server needs approved before it will contact it. */
  let needsApproval = $state<string | null>(null);
  let busy = $state(false);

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

  async function probe(e?: SubmitEvent) {
    if (e) kindHint = null;
    e?.preventDefault();
    busy = true;
    error = '';
    needsApproval = null;
    probed = null;
    try {
      const body: ProbeConnection = { url };
      if (apiKey.trim()) body.api_key = apiKey.trim();
      if (kindHint) body.kind = kindHint;
      probed = await http.post<Probed>('/api/connections/probe', body);
      model = probed.caps.model ?? probed.caps.models?.[0] ?? '';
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
    const body: CreateConnection = { op_id: newOpId(), url: probed?.base_url ?? url };
    if (name.trim()) body.name = name.trim();
    if (model) body.model = model;
    if (apiKey.trim()) body.api_key = apiKey.trim();
    if (probed) body.kind = probed.caps.kind;
    try {
      const c = await http.post<Connection>('/api/connections', body);
      if (list.length === 0 || chosen === undefined) await app.setUserSetting('connection', c.id);
      url = '';
      name = '';
      apiKey = '';
      kindHint = null;
      probed = null;
      await load();
    } catch (err) {
      fail(err);
    } finally {
      busy = false;
    }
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

  /** Saves a new key, or removes the stored one with ''. The server checks the connection with it first. */
  async function setKey(c: Connection, key: string) {
    if (key === '' && !confirm(`Remove the API key from ${c.name}? Services that need one will refuse replies until a key is set again.`)) return;
    const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, api_key: key };
    try {
      await http.post(`/api/connections/${c.id}/update`, body);
      keyFor = null;
      newKey = '';
      app.toast(key ? 'Key saved.' : 'Key removed.');
    } catch (err) {
      // The server checks the connection with the change before saving it.
      app.toast(`${key ? 'The new key was not saved' : 'The key was kept, because the service did not answer without it'}. ${errText(err)}`, 'error');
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
    const body: TrashTarget = { op_id: newOpId(), kind: 'connection', id: c.id };
    try {
      await http.post('/api/trash/delete', body);
      await load();
    } catch (err) {
      app.toast(errText(err), 'error');
    }
  }

  function summary(c: Caps): string {
    const bits = [BACKEND_NAMES[c.kind] ?? c.kind];
    if (c.model) bits.push(c.model);
    if (c.context_length) bits.push(`${c.context_length.toLocaleString()} tokens of context`);
    if (!c.can_stream) bits.push('no streaming');
    return bits.join(' · ');
  }
</script>

<div class="cn">
  <h1>Connections</h1>
  <p class="muted">
    The model servers that write replies. Enter the address of a KoboldCpp, Ollama or llama.cpp server, the API root of an OpenAI-compatible service (vLLM, TabbyAPI, LM Studio, OpenRouter, for example <code>https://openrouter.ai/api/v1</code>), or <code>api.openai.com</code>, <code>api.anthropic.com</code> or <code>generativelanguage.googleapis.com</code> with your key. RustyTavern checks what it is before adding it.
  </p>

  <form onsubmit={probe}>
    <input type="url" placeholder="http://127.0.0.1:5001" bind:value={url} required aria-label="Server address" />
    <input type="password" placeholder="API key (if the service needs one)" bind:value={apiKey} autocomplete="off" aria-label="API key" />
    <button disabled={busy}>{busy && !probed ? 'Checking…' : 'Check'}</button>
  </form>
  <p class="muted small">Keys are stored on this server and never shown again. A key is only sent over https, or over http to this computer or your local network.</p>
  {#if error}
    <p class="error" role="alert">
      {error}
      {#if needsApproval}<button class="primary" onclick={approve}>Approve {needsApproval}</button>{/if}
    </p>
  {/if}
  {#if probed}
    <div class="found">
      <div>Found <b>{summary(probed.caps)}</b> at <code>{probed.base_url}</code>.</div>
      {#if isOpenAiFamily(probed.caps.kind)}
        <label class="small">
          <input
            type="checkbox"
            checked={probed.caps.kind === 'openai_chat'}
            disabled={busy}
            onchange={(e) => {
              kindHint = e.currentTarget.checked ? 'openai_chat' : 'openai';
              void probe();
            }}
          />
          Use chat completions. Most hosted models (OpenRouter, OpenAI) are made for chat; text completion gives full control of the prompt format.
        </label>
      {/if}
      <div class="row">
        {#if probed.caps.models?.length}
          {#if probed.caps.models.length > 12}
            <ModelPicker models={probed.caps.models} value={model} label="Model" onpick={(m) => (model = m)} />
          {:else}
            <select bind:value={model} aria-label="Model">
              {#each probed.caps.models as m (m)}<option value={m}>{m}</option>{/each}
            </select>
          {/if}
        {/if}
        <input placeholder="Name (optional)" bind:value={name} aria-label="Connection name" />
        <button class="primary" onclick={add} disabled={busy}>Add connection</button>
      </div>
    </div>
  {/if}

  <ul>
    {#each list as c (c.id)}
      <li>
        <div class="main">
          <div><b>{c.name}</b>{#if chosen === c.id}<span class="tag">used for replies</span>{/if}</div>
          <div class="muted small">{summary(c.caps)}</div>
          <code class="small">{c.base_url}</code>
          {#if isOpenAiFamily(c.kind)}
            <label class="small">
              <input type="checkbox" checked={c.kind === 'openai_chat'} onchange={(e) => setStyle(c, e.currentTarget.checked)} />
              Chat completions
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
                <input type="password" bind:value={newKey} placeholder="New API key" autocomplete="off" aria-label="New API key for {c.name}" />
                <button disabled={!newKey.trim()}>Save key</button>
                <button type="button" onclick={() => ((keyFor = null), (newKey = ''))}>Cancel</button>
              </form>
            {:else if c.has_key}
              <span>🔑 Key set</span>
              <button class="link" onclick={() => ((keyFor = c.id), (newKey = ''))}>Replace</button>
              <button class="link" onclick={() => setKey(c, '')}>Remove</button>
            {:else}
              <span class="muted">No API key</span>
              <button class="link" onclick={() => ((keyFor = c.id), (newKey = ''))}>Add key</button>
            {/if}
          </div>
        </div>
        <div class="row">
          {#if c.caps.models && c.caps.models.length > 12}
            <ModelPicker models={c.caps.models} value={c.caps.model ?? ''} label="Model for {c.name}" onpick={(m) => switchModel(c, m)} />
          {:else if c.caps.models && c.caps.models.length > 1}
            <select value={c.caps.model ?? ''} aria-label="Model for {c.name}" onchange={(e) => switchModel(c, e.currentTarget.value)}>
              {#each c.caps.models as m (m)}<option value={m}>{m}</option>{/each}
            </select>
          {/if}
          {#if chosen !== c.id}<button onclick={() => app.setUserSetting('connection', c.id)}>Use for replies</button>{/if}
          <button onclick={() => refresh(c)}>Check again</button>
          <button class="danger" onclick={() => remove(c)}>Remove</button>
        </div>
      </li>
    {:else}
      <li class="muted">No connections yet. Replies need one.</li>
    {/each}
  </ul>
</div>

<style>
  .cn { padding: 16px; max-width: 720px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0 0 4px; font-size: 22px; }
  form { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin: 12px 0; }
  form input { flex: 1; min-width: 220px; }
  .found { background: var(--panel); border-radius: 8px; padding: 10px; display: grid; gap: 8px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .error { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  ul { list-style: none; padding: 0; display: grid; gap: 6px; margin-top: 14px; }
  li { display: flex; gap: 10px; align-items: center; justify-content: space-between; background: var(--panel); border-radius: 8px; padding: 8px 10px; flex-wrap: wrap; }
  .main { display: grid; gap: 2px; min-width: 0; }
  .small { font-size: 12px; }
  .key { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .inline { display: flex; gap: 6px; margin: 0; flex-wrap: wrap; }
  .link { background: none; border: none; color: var(--accent); cursor: pointer; padding: 0 2px; font-size: 12px; }
  .tag { font-size: 11px; padding: 1px 6px; border-radius: 6px; background: var(--accent); color: var(--bg); margin-left: 6px; }
</style>
