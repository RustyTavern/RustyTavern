<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A card's source changed (LIB-07), or a changed copy was dropped in the
     drop folder (LIB-05): check one card on request, see what changed next
     to your own edits, and take it field by field. Nothing changes until
     Accept; the old version stays in the history. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { AcceptUpdate, CharacterView, DismissUpdate, RemoteUpdate, RemoteUpdateView, SetWatch } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';

  let { id, view, onchanged }: { id: number; view: CharacterView; onchanged: () => Promise<void> } = $props();

  let update = $state<RemoteUpdate | null>(null);
  let keep = $state<Record<string, boolean>>({});
  let keepImage = $state(false);
  let busy = $state(false);
  let checked = $state('');

  // A character with no source can still have an update waiting, from a
  // card dropped in the drop folder; the library's list knows about it.
  const updateId = $derived(view.source?.update_id ?? (library.updates.has(id) ? 0 : null));
  const newLabel = $derived(view.source ? 'At the source' : 'New card');

  async function load() {
    if (updateId === null) {
      update = null;
      return;
    }
    try {
      const r = await http.get<RemoteUpdateView>(`/api/characters/${id}/remote-update`);
      update = r.update;
      // Where both sides changed a field, keeping yours is the safe default.
      keep = Object.fromEntries((r.update?.changes ?? []).map((c) => [c.field, r.update!.conflicts.includes(c.field)]));
      keepImage = false;
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  $effect(() => {
    void updateId;
    void load();
  });

  async function check() {
    busy = true;
    checked = '';
    try {
      const r = await http.post<{ status: 'unchanged' | 'update' | 'gone' }>(`/api/characters/${id}/check`, {});
      checked =
        r.status === 'unchanged'
          ? 'No changes at the source.'
          : r.status === 'gone'
            ? 'The card is no longer at its source. Your copy is kept.'
            : 'The source has a newer card. See below.';
      await onchanged();
      void library.loadUpdates();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  const auto = $derived(view.source?.kind !== 'botbooru');
  const defaultDays = $derived(Number(app.userSettings['library.check_interval_days']?.value ?? 7) || 7);
  const days = $derived(view.source?.check_interval ? Math.round(view.source.check_interval / 86400) : null);

  /** Turns automatic checks on or off, with this card's interval (`null` uses the default). */
  async function setWatch(watch: boolean, interval: number | null) {
    const body: SetWatch = { op_id: newOpId(), watch, check_interval_days: interval };
    try {
      await http.post(`/api/characters/${id}/watch`, body);
      await onchanged();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function accept() {
    if (!update) return;
    busy = true;
    const body: AcceptUpdate = {
      op_id: newOpId(),
      base_rev: view.rev,
      update_id: update.id,
      keep: Object.keys(keep).filter((k) => keep[k]),
      keep_image: keepImage,
    };
    try {
      await http.post(`/api/characters/${id}/remote-update/accept`, body);
      app.toast('Update taken. The previous version is in the history.');
      await onchanged();
      void library.loadUpdates();
    } catch (e) {
      app.toast(errText(e), 'error');
      await onchanged();
    } finally {
      busy = false;
    }
  }

  async function dismiss() {
    if (!update) return;
    busy = true;
    const body: DismissUpdate = { op_id: newOpId(), update_id: update.id };
    try {
      await http.post(`/api/characters/${id}/remote-update/dismiss`, body);
      await onchanged();
      void library.loadUpdates();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function show(v: unknown): string {
    if (v === undefined || v === null) return '(empty)';
    return typeof v === 'string' ? v || '(empty)' : JSON.stringify(v, null, 2);
  }

  const LABEL: Record<string, string> = { first_mes: 'First message', mes_example: 'Example messages', alternate_greetings: 'Other greetings', character_book: 'Lorebook', system_prompt: 'System prompt', post_history_instructions: 'Post-history instructions', creator_notes: 'Creator notes' };
  const label = (f: string) => LABEL[f] ?? f.replace(/_/g, ' ').replace(/^./, (c) => c.toUpperCase());
</script>

<section class="updates">
  <div class="row">
    <h3>Updates</h3>
    <span class="grow"></span>
    {#if view.source}<button onclick={check} disabled={busy}>{busy && !update ? 'Checking…' : 'Check for updates'}</button>{/if}
  </div>
  {#if checked}<p class="muted small">{checked}</p>{/if}
  {#if !view.source}
    <p class="muted small">A changed copy of this card was dropped in your drop folder.</p>
  {:else if auto}
    <div class="row small">
      <label><input type="checkbox" checked={view.source?.watch !== false} onchange={(e) => setWatch(e.currentTarget.checked, days)} /> Check automatically</label>
      <label>
        every
        <input
          class="days"
          type="number"
          min="1"
          step="1"
          value={days ?? ''}
          placeholder={String(defaultDays)}
          disabled={view.source?.watch === false}
          aria-label="Days between checks"
          onchange={(e) => {
            const v = e.currentTarget.value.trim() === '' ? null : Math.max(1, Math.round(Number(e.currentTarget.value)));
            if (v === null || Number.isFinite(v)) void setWatch(true, v);
          }}
        />
        days{days === null ? ' (your default)' : ''}
      </label>
    </div>
  {:else}
    <p class="muted small">Botbooru cards are not checked automatically. Use Check for updates when you want to know.</p>
  {/if}

  {#if update}
    <p class="small">
      Found {new Date(update.found_at * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })}{update.remote_updated ? `, changed at the source ${update.remote_updated}` : ''}.
      {#if update.yours.length}You changed {update.yours.map((y) => label(y.field)).join(', ')} since the last sync.{/if}
    </p>
    {#if update.changes.length === 0 && !update.image_changed}
      <p class="muted small">Only details that are not shown here changed.</p>
    {/if}
    <ul>
      {#each update.changes as c (c.field)}
        <li class={{ conflict: update.conflicts.includes(c.field) }}>
          <div class="row">
            <b>{label(c.field)}</b>
            <span class="muted small">{c.change}</span>
            {#if update.conflicts.includes(c.field)}<span class="warn small">you changed this too</span>{/if}
            <span class="grow"></span>
            <label class="small"><input type="checkbox" bind:checked={keep[c.field]} /> Keep mine</label>
          </div>
          <div class="cmp">
            <div class={{ dim: !keep[c.field] }}><span class="muted small">Now</span><pre>{show(c.current)}</pre></div>
            <div class={{ dim: keep[c.field] }}><span class="muted small">{newLabel}</span><pre>{show(c.new)}</pre></div>
          </div>
        </li>
      {/each}
      {#if update.image_changed}
        <li>
          <div class="row">
            <b>Image</b>
            <span class="grow"></span>
            <label class="small"><input type="checkbox" bind:checked={keepImage} /> Keep mine</label>
          </div>
          <div class="cmp imgs">
            {#if view.image}<img src={`/api/images/${view.image}/small`} alt="Current" class={{ dim: !keepImage }} />{/if}
            {#if update.image_hash}<img src={`/api/images/${update.image_hash}/small`} alt={newLabel} class={{ dim: keepImage }} />{/if}
          </div>
        </li>
      {/if}
    </ul>
    <div class="row">
      <button onclick={accept} disabled={busy}>Take the update</button>
      <button onclick={dismiss} disabled={busy}>Dismiss</button>
    </div>
  {/if}
</section>

<style>
  .updates { display: grid; gap: 8px; border: 1px solid var(--border); border-radius: var(--radius); padding: 10px; }
  h3 { margin: 0; font-size: 15px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .grow { flex: 1; }
  .days { width: 60px; }
  .small { font-size: 12px; margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
  li.conflict { border-left: 3px solid var(--accent); padding-left: 8px; }
  .warn { color: var(--accent); }
  .cmp { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  pre { white-space: pre-wrap; word-break: break-word; max-height: 160px; overflow: auto; margin: 2px 0 0; font: inherit; font-size: 12px; background: var(--bg-2); padding: 6px; border-radius: 6px; }
  .dim { opacity: 0.45; }
  .imgs img { width: 96px; height: 96px; object-fit: cover; border-radius: 8px; }
  @media (max-width: 520px) { .cmp { grid-template-columns: 1fr; } }
</style>
