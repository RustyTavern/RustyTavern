<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TrashItem, TrashTarget } from '../../lib/api/types';

  let items = $state<TrashItem[]>([]);
  let loading = $state(true);
  let error = $state('');

  async function load() {
    loading = true;
    try {
      items = await http.get<TrashItem[]>('/api/trash');
      error = '';
    } catch (e) {
      error = errText(e);
    } finally {
      loading = false;
    }
  }

  onMount(load);

  async function act(it: TrashItem, action: 'restore' | 'purge') {
    if (action === 'purge' && !confirm(`Delete “${it.name}” forever? This cannot be undone.`)) return;
    const body: TrashTarget = { op_id: newOpId(), kind: it.kind, id: it.id };
    try {
      const r = await http.post<{ purged?: boolean }>(`/api/trash/${action}`, body);
      if (action === 'purge' && r.purged === false) app.toast('Kept in the trash: something outside the trash still uses it.', 'info');
      await load();
      if (it.kind === 'chat') void app.loadChats();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }
</script>

<div class="trash">
  <h1>Trash</h1>
  <p class="muted">
    Deleted items stay here for 30 days, then are removed for good.
    <button class="icon" onclick={() => app.open({ kind: 'cleanup' })}>Clean up chats and characters…</button>
  </p>
  {#if error}<p class="error">{error}</p>{/if}
  {#if loading}
    <p class="muted">Loading…</p>
  {:else if items.length === 0}
    <p class="muted">The trash is empty.</p>
  {:else}
    <ul>
      {#each items as it (`${it.kind}:${it.id}`)}
        <li>
          <span class="kind">{it.kind}</span>
          <span class="name">{it.name}</span>
          <span class="muted when">{new Date(it.deleted_at * 1000).toLocaleString()}</span>
          <button onclick={() => act(it, 'restore')}>Restore</button>
          <button class="danger" onclick={() => act(it, 'purge')}>Delete forever</button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .trash { padding: 16px; max-width: 760px; }
  h1 { margin: 0 0 4px; font-size: 22px; }
  ul { list-style: none; padding: 0; display: grid; gap: 6px; }
  li { display: grid; grid-template-columns: auto 1fr auto auto; gap: 4px 10px; align-items: center; background: var(--panel); border-radius: 8px; padding: 8px 10px; }
  .kind { font-size: 11px; text-transform: uppercase; color: var(--muted); }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .when { grid-column: 2; font-size: 12px; }
  @media (max-width: 520px) { li { grid-template-columns: 1fr auto; } .kind, .when { grid-column: 1 / -1; } }
</style>
