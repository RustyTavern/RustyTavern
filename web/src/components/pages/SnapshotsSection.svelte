<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Safe mode and settings snapshots (SYS-11). A snapshot holds all of this
     account's settings; restoring one sets them back, and the settings it
     replaces are snapshotted first, so a restore can be undone too. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';

  interface Snapshot {
    id: number;
    label: 'start' | 'manual' | 'before_restore' | string;
    created_at: number;
    keys: number;
  }

  let snapshots = $state<Snapshot[] | null>(null);
  let error = $state('');
  let busy = $state(false);
  let showAll = $state(false);

  const LABELS: Record<string, string> = {
    start: 'At a start',
    manual: 'Taken by you',
    before_restore: 'Before a restore',
  };

  async function load() {
    try {
      snapshots = (await http.get<{ snapshots: Snapshot[] }>('/api/settings/snapshots')).snapshots;
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  $effect(() => {
    void load();
  });

  async function take() {
    busy = true;
    try {
      await http.post('/api/settings/snapshots', { op_id: newOpId() });
      app.toast('Snapshot taken.');
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function restore(s: Snapshot, undo = false) {
    if (!undo && !confirm(`Set your settings back to how they were ${when(s.created_at)}? The current ones are kept as a snapshot first, so this can be undone.`)) return;
    busy = true;
    try {
      const r = await http.post<{ kept: number; changed: number }>(`/api/settings/snapshots/${s.id}/restore`, { op_id: newOpId() });
      await load();
      const kept = snapshots?.find((x) => x.id === r.kept);
      const msg = r.changed ? `${r.changed} ${r.changed === 1 ? 'setting' : 'settings'} set back.` : 'Nothing was different.';
      if (undo || !kept || !r.changed) app.toast(undo ? 'Undone.' : msg);
      else app.toast(msg, 'info', { label: 'Undo', run: () => void restore(kept, true) });
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  const when = (secs: number) => new Date(secs * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
  const shown = $derived(snapshots ? (showAll ? snapshots : snapshots.slice(0, 5)) : []);
</script>

<section>
  <h2>Safe mode and settings history</h2>
  {#if app.safeMode?.active}
    <p>
      <b>Safe mode is on</b>{app.safeMode.reason === 'failed_starts' ? `, because the last ${app.safeMode.limit} starts did not finish loading` : app.safeMode.reason === 'requested' ? ', because the server was started with it' : ''}. Extensions and custom CSS are not loaded. Nothing has been changed or deleted.
    </p>
    {#if app.me?.admin}
      <div class="row"><button onclick={() => app.leaveSafeMode()}>Turn off safe mode</button></div>
    {:else}
      <p class="muted">An administrator can turn it off.</p>
    {/if}
  {:else}
    <p class="muted">If RustyTavern stops loading after a change, it starts in safe mode, without extensions and custom CSS, so you can set things back here.</p>
  {/if}

  <div class="row">
    <button onclick={take} disabled={busy}>Take a snapshot of my settings</button>
    <span class="muted small">One is also taken at each start when settings changed. The newest 20 are kept.</span>
  </div>
  {#if error}
    <p class="error">{error} <button onclick={load}>Try again</button></p>
  {:else if snapshots && snapshots.length === 0}
    <p class="muted small">No snapshots yet.</p>
  {:else if snapshots}
    <ul>
      {#each shown as s (s.id)}
        <li>
          <span>{when(s.created_at)}</span>
          <span class="muted small">{LABELS[s.label] ?? s.label} · {s.keys} {s.keys === 1 ? 'setting' : 'settings'}</span>
          <span class="grow"></span>
          <button class="small" disabled={busy} onclick={() => restore(s)}>Restore</button>
        </li>
      {/each}
    </ul>
    {#if snapshots.length > 5}
      <button class="link" onclick={() => (showAll = !showAll)}>{showAll ? 'Show fewer' : `Show all ${snapshots.length}`}</button>
    {/if}
  {/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .small { font-size: 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; font-size: 13px; }
  .grow { flex: 1; }
  .link { background: none; border: none; color: var(--accent); font-size: 12px; cursor: pointer; padding: 0; justify-self: start; }
  .error { color: var(--danger, #e66); }
</style>
