<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Image archive (LIB-13), for admins: old card images that no current
     card, persona or waiting update uses can be moved into the archive as
     compressed copies, and put back. Archived images keep their URLs and
     still load, so nothing in the app breaks. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId, qs } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';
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
    if (bytes < 1024 * 1024) return `${Math.max(0, Math.round(bytes / 1024)).toLocaleString()} KB`;
    if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
    return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  }
  const images = (n: number) => `${n.toLocaleString()} ${n === 1 ? 'image' : 'images'}`;

  async function run() {
    busy = true;
    try {
      const r = await http.post<Totals>('/api/archive/run', { op_id: newOpId(), ...limits() });
      app.toast(r.images ? `Archived ${images(r.images)}: ${size(r.bytes)} now takes ${size(r.archived_bytes)}.` : 'Nothing to archive with these limits.');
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
      if (r.damaged.length) app.toast(`Put back ${images(r.images)}. ${images(r.damaged.length)} could not be read and stayed in the archive.`, 'error');
      else app.toast(r.images ? `Put back ${images(r.images)}.` : 'Nothing was archived.');
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
      confirming = null;
      await load();
    }
  }

  const sorted = $derived([...library.characters].sort((a, b) => a.name.localeCompare(b.name)));
  const whose = $derived(character === null ? '' : ` of ${library.byId(character)?.name ?? 'this character'}`);
</script>

<section>
  <h2>Image archive</h2>
  <p class="muted">
    Old card images that no current card, persona or waiting update uses can move into the archive as compressed copies. They keep their links and still open; thumbnails stay as they are. Shared by everyone on this server.
  </p>
  <div class="row">
    <label>Replaced at least <input type="number" min="0" step="1" bind:value={days} aria-label="Days since replaced" /> days ago</label>
    <label>and at least <input type="number" min="0" step="1" bind:value={minKb} aria-label="Smallest size in KB" /> KB</label>
  </div>
  <label>
    Character
    <select value={character ?? ''} onchange={(e) => (character = e.currentTarget.value ? Number(e.currentTarget.value) : null)}>
      <option value="">All characters</option>
      {#each sorted as c (c.id)}<option value={c.id}>{c.name}{c.creator ? ` (${c.creator})` : ''}</option>{/each}
    </select>
  </label>

  {#if error}
    <p class="error">{error} <button onclick={load}>Try again</button></p>
  {:else if status}
    <p>
      {#if status.candidates.images}
        {images(status.candidates.images)}{whose} ({size(status.candidates.bytes)}) can be archived.
      {:else}
        Nothing{whose} to archive with these limits.
      {/if}
      <span class="muted">In the archive: {images(status.archived.images)}, {size(status.archived.bytes)} stored in {size(status.archived.archived_bytes)}.</span>
    </p>
    {#if confirming}
      <div class="confirm" role="alertdialog" aria-label="Confirm" {@attach closable(() => (confirming = null))}>
        <p>
          {#if confirming === 'run'}
            Move {images(status.candidates.images)}{whose} into the archive? You can put {status.candidates.images === 1 ? 'it' : 'them'} back at any time.
          {:else}
            Put back every archived image{whose}?
          {/if}
        </p>
        <div class="row">
          <button class="primary" disabled={busy} onclick={confirming === 'run' ? run : restore}>
            {busy ? 'Working…' : confirming === 'run' ? 'Archive' : 'Put back'}
          </button>
          <button disabled={busy} onclick={() => (confirming = null)}>Cancel</button>
        </div>
      </div>
    {:else}
      <div class="row">
        <button disabled={!status.candidates.images} onclick={() => (confirming = 'run')}>Archive {images(status.candidates.images)}…</button>
        <button disabled={!status.archived.images} onclick={() => (confirming = 'restore')}>Put back archived images{whose}…</button>
      </div>
    {/if}
  {:else}
    <p class="muted">Looking…</p>
  {/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  input[type='number'] { width: 72px; }
  select { max-width: 100%; }
  .confirm { display: grid; gap: 6px; border: 1px solid var(--accent); border-radius: var(--radius); padding: 8px 10px; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
  .error { color: var(--danger, #e66); }
</style>
