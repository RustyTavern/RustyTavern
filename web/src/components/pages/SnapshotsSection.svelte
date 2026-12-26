<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Safe mode and settings snapshots (SYS-11). A snapshot holds all of this
     account's settings; restoring one sets them back, and the settings it
     replaces are snapshotted first, so a restore can be undone too. -->
<script lang="ts">
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { around, fmt, t, type PlainKey } from '../../lib/i18n/index.svelte';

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

  const LABELS: Record<string, PlainKey> = {
    start: 'admin.snapshots.label.start',
    manual: 'admin.snapshots.label.manual',
    before_restore: 'admin.snapshots.label.beforeRestore',
  };
  const label = (l: string) => (LABELS[l] ? t(LABELS[l]) : l);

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
      app.toast(t('admin.snapshots.taken'));
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function restore(s: Snapshot, undo = false) {
    if (!undo && !await askConfirm(t('admin.snapshots.confirmRestore', { when: when(s.created_at) }))) return;
    busy = true;
    try {
      const r = await http.post<{ kept: number; changed: number }>(`/api/settings/snapshots/${s.id}/restore`, { op_id: newOpId() });
      await load();
      const kept = snapshots?.find((x) => x.id === r.kept);
      const msg = r.changed ? t('admin.snapshots.setBack', { count: r.changed }) : t('admin.snapshots.nothingDifferent');
      if (undo || !kept || !r.changed) app.toast(undo ? t('admin.snapshots.undone') : msg);
      else app.toast(msg, 'info', { label: t('common.action.undo'), run: () => void restore(kept, true) });
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  const when = (secs: number) => fmt.dateTime(secs * 1000);
  const safeModeText = $derived.by(() => {
    const m = app.safeMode;
    if (m?.reason === 'failed_starts') return around('admin.snapshots.safeMode.failedStarts', 'on', { on: '', limit: m.limit ?? 0 });
    if (m?.reason === 'requested') return around('admin.snapshots.safeMode.requested', 'on', { on: '' });
    return around('admin.snapshots.safeMode.default', 'on', { on: '' });
  });
  const shown = $derived(snapshots ? (showAll ? snapshots : snapshots.slice(0, 5)) : []);
</script>

<section data-setting="safe_mode">
  <h2>{t('admin.snapshots.title')}</h2>
  {#if app.safeMode?.active}
    <p>
      {safeModeText[0]}<b>{t('admin.snapshots.on')}</b>{safeModeText[1]}
    </p>
    {#if app.me?.admin}
      <div class="row"><button onclick={() => app.leaveSafeMode()}>{t('admin.snapshots.turnOff')}</button></div>
    {:else}
      <p class="muted">{t('admin.snapshots.adminCanTurnOff')}</p>
    {/if}
  {:else}
    <p class="muted">{t('admin.snapshots.about')}</p>
  {/if}

  <div class="row" data-setting="snapshots.take">
    <button onclick={take} disabled={busy}>{t('admin.snapshots.take')}</button>
    <span class="muted small">{t('admin.snapshots.takeAbout')}</span>
  </div>
  {#if error}
    <p class="error">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
  {:else if snapshots && snapshots.length === 0}
    <p class="muted small">{t('admin.snapshots.none')}</p>
  {:else if snapshots}
    <ul>
      {#each shown as s (s.id)}
        <li>
          <span>{when(s.created_at)}</span>
          <span class="muted small">{label(s.label)} · {t('admin.snapshots.settings', { count: s.keys })}</span>
          <span class="grow"></span>
          <button class="small" disabled={busy} onclick={() => restore(s)}>{t('admin.snapshots.restore')}</button>
        </li>
      {/each}
    </ul>
    {#if snapshots.length > 5}
      <button class="link" onclick={() => (showAll = !showAll)}>{showAll ? t('admin.snapshots.showFewer') : t('admin.snapshots.showAll', { count: snapshots.length })}</button>
    {/if}
  {/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .small { font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; font-size: var(--text-md); }
  .grow { flex: 1; }
  .link { background: none; border: none; color: var(--accent); font-size: var(--text-sm); cursor: pointer; padding: 0; justify-self: start; }
  .error { color: var(--danger); }
</style>
