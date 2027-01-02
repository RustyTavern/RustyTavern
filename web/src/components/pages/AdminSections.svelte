<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Server administration, for admins: accounts, what takes space on disk,
     database backups, background work, and the image archive. -->
<script lang="ts">
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import { around, fmt, t, type PlainKey } from '../../lib/i18n/index.svelte';
  import { bytes } from '../../lib/ui/size';
  import ArchiveSection from '../library/ArchiveSection.svelte';

  let { active = true }: { active?: boolean } = $props();

  interface Account {
    id: number;
    handle: string;
    admin: boolean;
    has_password: boolean;
    disabled: boolean;
    rev: number;
    created_at: number;
    characters: number;
    chats: number;
    messages: number;
    sessions: number;
  }
  interface Part {
    files: number;
    bytes: number;
  }
  interface Storage {
    folder: string;
    database_bytes: number;
    images: Part;
    archive: Part;
    backups: Part;
    models: Part;
    accounts: { id: number; handle: string; files: number; bytes: number }[];
  }
  interface Backup {
    file: string;
    label: string | null;
    at_ms: number;
    bytes: number;
  }
  type RetentionKey = 'backups.hourly' | 'backups.daily' | 'backups.weekly' | 'backups.max_gb';
  interface Setting {
    value: number;
    rev: number;
  }
  interface BackupList {
    backups: Backup[];
    total_bytes: number;
    settings: Record<RetentionKey, Setting>;
  }
  interface Jobs {
    generations_queued: number;
    generations_running: number;
    inbox_queued: number;
    inbox_failed_recently: number;
    updates_pending: number;
    watched_sources: number;
    search_unindexed: number;
    jsonl_unwritten_changes: number;
    generating: boolean;
  }

  let users = $state<Account[] | null>(null);
  let you = $state(0);
  let storage = $state<Storage | null>(null);
  let backups = $state<Backup[] | null>(null);
  let backupBytes = $state(0);
  let keep = $state<Record<RetentionKey, Setting> | null>(null);
  let jobs = $state<Jobs | null>(null);
  let error = $state('');
  let busy = $state(false);

  async function loadUsers() {
    const r = await http.get<{ users: Account[]; you: number }>('/api/admin/users');
    users = r.users;
    you = r.you;
  }
  const loadStorage = async () => (storage = await http.get<Storage>('/api/admin/storage'));
  async function loadBackups() {
    const r = await http.get<BackupList>('/api/admin/backups');
    backups = r.backups;
    backupBytes = r.total_bytes;
    keep = r.settings;
  }
  const loadJobs = async () => (jobs = await http.get<Jobs>('/api/admin/jobs'));

  async function loadAll() {
    try {
      await Promise.all([loadUsers(), loadStorage(), loadBackups(), loadJobs()]);
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  // Background work changes on its own; refresh it while the page is shown.
  $effect(() => {
    if (!active) return;
    void loadAll();
    const timer = setInterval(() => {
      if (document.visibilityState === 'visible') void loadJobs().catch(() => undefined);
    }, 5000);
    return () => clearInterval(timer);
  });

  // New account form.
  let newHandle = $state('');
  let newPassword = $state('');
  let newAdmin = $state(false);
  const MIN_PASSWORD = 8;

  async function addUser() {
    busy = true;
    try {
      await http.post('/api/admin/users', { op_id: newOpId(), handle: newHandle.trim(), password: newPassword, admin: newAdmin });
      app.toast(t('admin.accounts.made', { name: newHandle.trim() }));
      newHandle = '';
      newPassword = '';
      newAdmin = false;
      await loadUsers();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  /** `box` is the checkbox that asked; it is put back when the change does not happen. */
  async function update(u: Account, change: { admin?: boolean; disabled?: boolean }, box: HTMLInputElement) {
    const undo = () => (box.checked = !box.checked);
    if (change.disabled && !await askConfirm(t('admin.accounts.confirmDisable', { name: u.handle }))) return undo();
    if (change.admin === false && !await askConfirm(t('admin.accounts.confirmDemote', { name: u.handle }))) return undo();
    try {
      await http.post(`/api/admin/users/${u.id}/update`, { op_id: newOpId(), base_rev: u.rev, ...change });
    } catch (e) {
      undo();
      app.toast(e instanceof ApiError && e.status === 409 ? t('admin.accounts.conflict') : errText(e), 'error');
    }
    await loadUsers().catch(() => undefined);
  }

  let pwFor = $state<number | null>(null);
  let pw = $state('');

  async function setPassword(u: Account) {
    busy = true;
    try {
      await http.post(`/api/admin/users/${u.id}/password`, { op_id: newOpId(), password: pw });
      app.toast(u.id === you ? t('admin.accounts.selfPasswordChanged') : t('admin.accounts.passwordSet', { name: u.handle }));
      pwFor = null;
      pw = '';
      await loadUsers();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function backupNow() {
    busy = true;
    try {
      const r = await http.post<{ file: string; bytes: number }>('/api/admin/backups', { op_id: newOpId() });
      app.toast(t('admin.backups.made', { file: r.file, size: size(r.bytes) }));
      await Promise.all([loadBackups(), loadStorage()]);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  const RETENTION: { key: RetentionKey; label: PlainKey; max: number; step: number | 'any' }[] = [
    { key: 'backups.hourly', label: 'admin.backups.hourly', max: 168, step: 1 },
    { key: 'backups.daily', label: 'admin.backups.daily', max: 90, step: 1 },
    { key: 'backups.weekly', label: 'admin.backups.weekly', max: 52, step: 1 },
    { key: 'backups.max_gb', label: 'admin.backups.maxGb', max: 100000, step: 'any' },
  ];
  const GIB = 1024 * 1024 * 1024;

  /** Saves one retention setting; the server removes what it no longer keeps. */
  async function saveKeep(key: RetentionKey, box: HTMLInputElement) {
    if (!keep) return;
    const value = Number(box.value);
    if (box.value === '' || !box.checkValidity() || value === keep[key].value) {
      box.value = String(keep[key].value);
      return;
    }
    try {
      const r = await http.post<{ rev: number; removed: number }>('/api/admin/backups/settings', {
        op_id: newOpId(),
        key,
        value,
        base_rev: keep[key].rev,
      });
      app.toast(r.removed ? t('admin.backups.savedRemoved', { count: r.removed }) : t('admin.backups.saved'));
    } catch (e) {
      app.toast(e instanceof ApiError && e.status === 409 ? t('admin.backups.conflict') : errText(e), 'error');
    }
    await Promise.all([loadBackups(), loadStorage()]).catch(() => undefined);
  }

  const size = bytes;
  const n = (x: number) => fmt.number(x);
  const day = (secs: number) => fmt.date(secs * 1000);
  const when = (ms: number) => fmt.dateTime(ms);
  const folderText = $derived(around('admin.storage.folder', 'folder', { folder: '' }));

  const total = $derived(
    storage
      ? storage.database_bytes + storage.images.bytes + storage.archive.bytes + storage.backups.bytes + storage.models.bytes + storage.accounts.reduce((s, a) => s + a.bytes, 0)
      : 0,
  );
  const JOBS: { key: Exclude<keyof Jobs, 'generating'>; label: PlainKey }[] = [
    { key: 'generations_running', label: 'admin.jobs.generationsRunning' },
    { key: 'generations_queued', label: 'admin.jobs.generationsQueued' },
    { key: 'inbox_queued', label: 'admin.jobs.inboxQueued' },
    { key: 'inbox_failed_recently', label: 'admin.jobs.inboxFailed' },
    { key: 'updates_pending', label: 'admin.jobs.updatesPending' },
    { key: 'watched_sources', label: 'admin.jobs.watchedSources' },
    { key: 'search_unindexed', label: 'admin.jobs.searchUnindexed' },
    { key: 'jsonl_unwritten_changes', label: 'admin.jobs.jsonlUnwritten' },
  ];
</script>

<div class="admin">
  {#if error}
    <p class="error">{error} <button onclick={loadAll}>{t('common.action.retry')}</button></p>
  {/if}

  <section data-setting="accounts">
    <h2>{t('admin.accounts.title')}</h2>
    {#if users}
      <ul class="users">
        {#each users as u (u.id)}
          <li class={{ off: u.disabled }}>
            <div class="row">
              <b>{u.handle}</b>
              {#if u.id === you}<span class="tag">{t('admin.accounts.you')}</span>{/if}
              {#if u.admin}<span class="tag">{t('admin.accounts.admin')}</span>{/if}
              {#if u.disabled}<span class="tag warn">{t('admin.accounts.signInOff')}</span>{/if}
              {#if !u.has_password}<span class="tag warn">{t('admin.accounts.noPassword')}</span>{/if}
              <span class="grow"></span>
              <span class="muted small">{t('admin.accounts.since', { date: day(u.created_at) })}</span>
            </div>
            <div class="muted small">
              {t('admin.accounts.stats', { characters: u.characters, chats: u.chats, messages: u.messages, count: u.sessions })}
            </div>
            <div class="row">
              <label class="small"><input type="checkbox" checked={u.admin} onchange={(e) => update(u, { admin: e.currentTarget.checked }, e.currentTarget)} /> {t('admin.accounts.administrator')}</label>
              {#if u.id !== you}
                <label class="small"><input type="checkbox" checked={!u.disabled} onchange={(e) => update(u, { disabled: !e.currentTarget.checked }, e.currentTarget)} /> {t('admin.accounts.canSignIn')}</label>
              {/if}
              <button class="small" onclick={() => ((pwFor = pwFor === u.id ? null : u.id), (pw = ''))}>{u.has_password ? t('admin.accounts.setNewPassword') : t('admin.accounts.setPassword')}</button>
            </div>
            {#if pwFor === u.id}
              <form class="row" data-credential onsubmit={(e) => (e.preventDefault(), void setPassword(u))}>
                <input type="password" bind:value={pw} autocomplete="new-password" placeholder={t('admin.accounts.passwordPlaceholder', { min: MIN_PASSWORD })} aria-label={t('admin.accounts.passwordFor', { name: u.handle })} />
                <button type="submit" disabled={busy || pw.length < MIN_PASSWORD}>{t('admin.accounts.savePassword')}</button>
                <button type="button" onclick={() => (pwFor = null)}>{t('common.action.cancel')}</button>
              </form>
              <p class="muted small">{u.id === you ? t('admin.accounts.selfSignedOut') : t('admin.accounts.otherSignedOut', { name: u.handle })}</p>
            {/if}
          </li>
        {/each}
      </ul>
      <form class="add" data-setting="accounts.add" data-credential onsubmit={(e) => (e.preventDefault(), void addUser())}>
        <h3>{t('admin.accounts.addTitle')}</h3>
        <div class="row">
          <input bind:value={newHandle} placeholder={t('admin.accounts.namePlaceholder')} aria-label={t('admin.accounts.nameLabel')} autocomplete="off" spellcheck="false" />
          <input type="password" bind:value={newPassword} placeholder={t('admin.accounts.newPasswordPlaceholder', { min: MIN_PASSWORD })} aria-label={t('admin.accounts.newPasswordLabel')} autocomplete="new-password" />
          <label class="small"><input type="checkbox" bind:checked={newAdmin} /> {t('admin.accounts.administrator')}</label>
          <button type="submit" disabled={busy || !newHandle.trim() || newPassword.length < MIN_PASSWORD}>{t('admin.accounts.add')}</button>
        </div>
        <p class="muted small">{t('admin.accounts.about')}</p>
      </form>
    {:else if !error}
      <p class="muted">{t('common.state.loading')}</p>
    {/if}
  </section>

  <section data-setting="jobs">
    <h2>{t('admin.jobs.title')}</h2>
    {#if jobs}
      <p class="small">{jobs.generating ? t('admin.jobs.generating') : t('admin.jobs.idle')}</p>
      <dl>
        {#each JOBS as j (j.key)}
          <dt>{t(j.label)}</dt>
          <dd class={{ zero: jobs[j.key] === 0 }}>{n(jobs[j.key])}</dd>
        {/each}
      </dl>
    {/if}
  </section>

  <section data-setting="storage">
    <h2>{t('admin.storage.title')}</h2>
    {#if storage}
      <p class="small">{folderText[0]}<code>{storage.folder}</code>{folderText[1]}</p>
      <dl>
        <dt>{t('admin.storage.database')}</dt><dd>{size(storage.database_bytes)}</dd>
        <dt>{t('admin.storage.images')}</dt><dd>{size(storage.images.bytes)} <span class="muted">{t('admin.storage.files', { count: storage.images.files })}</span></dd>
        <dt>{t('admin.storage.archive')}</dt><dd>{size(storage.archive.bytes)} <span class="muted">{t('admin.storage.files', { count: storage.archive.files })}</span></dd>
        <dt>{t('admin.storage.backups')}</dt><dd>{size(storage.backups.bytes)} <span class="muted">{t('admin.storage.files', { count: storage.backups.files })}</span></dd>
        <dt>{t('admin.storage.model')}</dt><dd>{size(storage.models.bytes)}</dd>
        {#each storage.accounts as a (a.id)}
          <dt>{t('admin.storage.accountFolders', { name: a.handle })}</dt><dd>{size(a.bytes)} <span class="muted">{t('admin.storage.accountFiles', { count: a.files })}</span></dd>
        {/each}
        <dt><b>{t('admin.storage.total')}</b></dt><dd><b>{size(total)}</b></dd>
      </dl>
    {/if}
  </section>

  <section>
    <h2>{t('admin.backups.title')}</h2>
    <div class="row" data-setting="backups">
      <button onclick={backupNow} disabled={busy}>{busy ? t('admin.backups.working') : t('admin.backups.now')}</button>
      <span class="muted small">{t('admin.backups.about')}</span>
    </div>
    {#if keep}
      <p class="small" data-testid="backup-use">
        {keep['backups.max_gb'].value > 0
          ? t('admin.backups.used', { size: size(backupBytes), limit: size(keep['backups.max_gb'].value * GIB) })
          : t('admin.backups.usedNoLimit', { size: size(backupBytes) })}
      </p>
      <fieldset class="keep">
        <legend>{t('admin.backups.keepTitle')}</legend>
        {#each RETENTION as r (r.key)}
          <label class="small" data-setting={r.key}>
            <span>{t(r.label)}</span>
            <input
              type="number"
              min="0"
              max={r.max}
              step={r.step}
              value={keep[r.key].value}
              data-key={r.key}
              onchange={(e) => saveKeep(r.key, e.currentTarget)}
            />
          </label>
        {/each}
        <p class="muted small">{t('admin.backups.keepAbout')}</p>
      </fieldset>
    {/if}
    {#if backups}
      {#if backups.length}
        <ul class="backups">
          {#each backups.slice(0, 20) as b (b.file)}
            <li>
              <span>{when(b.at_ms)}</span>
              <span class="muted small">{b.label ?? ''}</span>
              <span class="grow"></span>
              <span class="muted small">{size(b.bytes)}</span>
              <code class="small">{b.file}</code>
            </li>
          {/each}
        </ul>
        {#if backups.length > 20}<p class="muted small">{t('admin.backups.older', { count: backups.length - 20 })}</p>{/if}
      {:else}
        <p class="muted small">{t('admin.backups.none')}</p>
      {/if}
    {/if}
  </section>

  <ArchiveSection />
</div>

<style>
  .admin { display: grid; grid-template-columns: minmax(0, 1fr); gap: 22px; }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  h3 { margin: 0; font-size: var(--text-md); }
  p { margin: 0; }
  section { display: grid; gap: 6px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  .users li { border: 1px solid var(--border); border-radius: var(--radius); padding: 8px 10px; display: grid; gap: 4px; }
  .users li.off b { color: var(--muted); }
  .tag { font-size: var(--text-xs); padding: 0 6px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .tag.warn { border-color: var(--accent); color: var(--accent); }
  .add { display: grid; gap: 6px; border-top: 1px solid var(--border); padding-top: 8px; }
  .add input:not([type='checkbox']) { flex: 1; min-width: 160px; }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 2px 16px; margin: 0; font-size: var(--text-md); }
  dt { color: var(--muted); }
  dd { margin: 0; }
  dd.zero { color: var(--muted); }
  .keep { border: 1px solid var(--border); border-radius: var(--radius); padding: 8px 10px; display: grid; gap: 6px; margin: 0; }
  .keep legend { font-size: var(--text-md); padding: 0 4px; }
  .keep label { display: flex; gap: 8px; align-items: center; justify-content: space-between; }
  .keep input { width: 7em; }
  .backups li { display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; font-size: var(--text-md); }
  code { word-break: break-all; }
  .error { color: var(--danger); }
</style>
