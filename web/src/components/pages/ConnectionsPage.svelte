<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { ApproveEndpoint, Caps, Connection, CreateConnection, Probed, TrashTarget } from '../../lib/api/types';

  let list = $state<Connection[]>([]);
  let url = $state('');
  let name = $state('');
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

  async function probe(e?: SubmitEvent) {
    e?.preventDefault();
    busy = true;
    error = '';
    needsApproval = null;
    probed = null;
    try {
      probed = await http.post<Probed>('/api/connections/probe', { url });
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
    try {
      const c = await http.post<Connection>('/api/connections', body);
      if (list.length === 0 || chosen === undefined) await app.setUserSetting('connection', c.id);
      url = '';
      name = '';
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
    const bits = [c.kind === 'koboldcpp' ? 'KoboldCpp' : 'Ollama'];
    if (c.model) bits.push(c.model);
    if (c.context_length) bits.push(`${c.context_length.toLocaleString()} tokens of context`);
    if (!c.can_stream) bits.push('no streaming');
    return bits.join(' · ');
  }
</script>

<div class="cn">
  <h1>Connections</h1>
  <p class="muted">The model servers that write replies. Enter the address of a KoboldCpp or Ollama server; RustyTavern checks what it is before adding it.</p>

  <form onsubmit={probe}>
    <input type="url" placeholder="http://127.0.0.1:5001" bind:value={url} required aria-label="Server address" />
    <button disabled={busy}>{busy && !probed ? 'Checking…' : 'Check'}</button>
  </form>
  {#if error}
    <p class="error" role="alert">
      {error}
      {#if needsApproval}<button class="primary" onclick={approve}>Approve {needsApproval}</button>{/if}
    </p>
  {/if}
  {#if probed}
    <div class="found">
      <div>Found <b>{summary(probed.caps)}</b> at <code>{probed.base_url}</code>.</div>
      <div class="row">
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
        </div>
        <div class="row">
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
  .tag { font-size: 11px; padding: 1px 6px; border-radius: 6px; background: var(--accent); color: var(--bg); margin-left: 6px; }
</style>
