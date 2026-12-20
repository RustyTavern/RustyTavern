<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Server administration, for admins: accounts, what takes space on disk,
     database backups, background work, and the image archive. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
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
  let jobs = $state<Jobs | null>(null);
  let error = $state('');
  let busy = $state(false);

  async function loadUsers() {
    const r = await http.get<{ users: Account[]; you: number }>('/api/admin/users');
    users = r.users;
    you = r.you;
  }
  const loadStorage = async () => (storage = await http.get<Storage>('/api/admin/storage'));
  const loadBackups = async () => (backups = (await http.get<{ backups: Backup[] }>('/api/admin/backups')).backups);
  const loadJobs = async () => (jobs = await http.get<Jobs>('/api/admin/jobs'));

  async function loadAll() {
    try {
      await Promise.all([loadUsers(), loadStorage(), loadBackups(), loadJobs()]);
      error = '';
    } catch (e) {
      error = e instanceof ApiError && e.code === 'admin_only' ? 'Only an administrator can open this page.' : errText(e);
    }
  }

  // Background work changes on its own; refresh it while the page is shown.
  $effect(() => {
    if (!active) return;
    void loadAll();
    const t = setInterval(() => {
      if (document.visibilityState === 'visible') void loadJobs().catch(() => undefined);
    }, 5000);
    return () => clearInterval(t);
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
      app.toast(`Account ${newHandle.trim()} made. Give them the password to sign in.`);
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
    if (change.disabled && !confirm(`Turn off sign-in for ${u.handle}? Their sessions end now; their chats and characters are kept.`)) return undo();
    if (change.admin === false && !confirm(`Make ${u.handle} a regular account? They lose access to this page.`)) return undo();
    try {
      await http.post(`/api/admin/users/${u.id}/update`, { op_id: newOpId(), base_rev: u.rev, ...change });
    } catch (e) {
      undo();
      app.toast(e instanceof ApiError && e.status === 409 ? 'That account changed elsewhere. The current state is shown; try again.' : errText(e), 'error');
    }
    await loadUsers().catch(() => undefined);
  }

  let pwFor = $state<number | null>(null);
  let pw = $state('');

  async function setPassword(u: Account) {
    busy = true;
    try {
      await http.post(`/api/admin/users/${u.id}/password`, { op_id: newOpId(), password: pw });
      app.toast(u.id === you ? 'Password changed. Other devices are signed out.' : `Password for ${u.handle} set. They are signed out everywhere.`);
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
      app.toast(`Backup made: ${r.file} (${size(r.bytes)}).`);
      await Promise.all([loadBackups(), loadStorage()]);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function size(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 ** 2) return `${Math.round(bytes / 1024).toLocaleString()} KB`;
    if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
    return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  }
  const n = (x: number) => x.toLocaleString();
  const day = (secs: number) => new Date(secs * 1000).toLocaleDateString([], { dateStyle: 'medium' });
  const when = (ms: number) => new Date(ms).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });

  const total = $derived(
    storage
      ? storage.database_bytes + storage.images.bytes + storage.archive.bytes + storage.backups.bytes + storage.models.bytes + storage.accounts.reduce((s, a) => s + a.bytes, 0)
      : 0,
  );
  const JOBS: { key: Exclude<keyof Jobs, 'generating'>; label: string }[] = [
    { key: 'generations_running', label: 'Replies being written' },
    { key: 'generations_queued', label: 'Replies waiting' },
    { key: 'inbox_queued', label: 'Cards waiting to import' },
    { key: 'inbox_failed_recently', label: 'Card imports failed (last day)' },
    { key: 'updates_pending', label: 'Card updates waiting for review' },
    { key: 'watched_sources', label: 'Cards checked for updates' },
    { key: 'search_unindexed', label: 'Messages not yet ready for search by meaning' },
    { key: 'jsonl_unwritten_changes', label: 'Chat changes not yet in .jsonl files' },
  ];
</script>

<div class="admin">
  <h1>Server administration</h1>
  {#if error}
    <p class="error">{error} <button onclick={loadAll}>Try again</button></p>
  {/if}

  <section>
    <h2>Accounts</h2>
    {#if users}
      <ul class="users">
        {#each users as u (u.id)}
          <li class={{ off: u.disabled }}>
            <div class="row">
              <b>{u.handle}</b>
              {#if u.id === you}<span class="tag">you</span>{/if}
              {#if u.admin}<span class="tag">admin</span>{/if}
              {#if u.disabled}<span class="tag warn">sign-in off</span>{/if}
              {#if !u.has_password}<span class="tag warn">no password</span>{/if}
              <span class="grow"></span>
              <span class="muted small">since {day(u.created_at)}</span>
            </div>
            <div class="muted small">
              {n(u.characters)} characters, {n(u.chats)} chats, {n(u.messages)} messages, {n(u.sessions)} signed-in {u.sessions === 1 ? 'device' : 'devices'}
            </div>
            <div class="row">
              <label class="small"><input type="checkbox" checked={u.admin} onchange={(e) => update(u, { admin: e.currentTarget.checked }, e.currentTarget)} /> Administrator</label>
              {#if u.id !== you}
                <label class="small"><input type="checkbox" checked={!u.disabled} onchange={(e) => update(u, { disabled: !e.currentTarget.checked }, e.currentTarget)} /> Can sign in</label>
              {/if}
              <button class="small" onclick={() => ((pwFor = pwFor === u.id ? null : u.id), (pw = ''))}>{u.has_password ? 'Set a new password' : 'Set a password'}</button>
            </div>
            {#if pwFor === u.id}
              <form class="row" onsubmit={(e) => (e.preventDefault(), void setPassword(u))}>
                <input type="password" bind:value={pw} autocomplete="new-password" placeholder="At least {MIN_PASSWORD} characters" aria-label="New password for {u.handle}" />
                <button type="submit" disabled={busy || pw.length < MIN_PASSWORD}>Save password</button>
                <button type="button" onclick={() => (pwFor = null)}>Cancel</button>
              </form>
              <p class="muted small">{u.id === you ? 'Your other devices are signed out.' : `${u.handle} is signed out everywhere and signs in with the new password.`}</p>
            {/if}
          </li>
        {/each}
      </ul>
      <form class="add" onsubmit={(e) => (e.preventDefault(), void addUser())}>
        <h3>Add an account</h3>
        <div class="row">
          <input bind:value={newHandle} placeholder="Name to sign in with" aria-label="New account name" autocomplete="off" spellcheck="false" />
          <input type="password" bind:value={newPassword} placeholder="Password, at least {MIN_PASSWORD} characters" aria-label="New account password" autocomplete="new-password" />
          <label class="small"><input type="checkbox" bind:checked={newAdmin} /> Administrator</label>
          <button type="submit" disabled={busy || !newHandle.trim() || newPassword.length < MIN_PASSWORD}>Add</button>
        </div>
        <p class="muted small">Each account has its own characters, chats and settings. Images are shared on this server.</p>
      </form>
    {:else if !error}
      <p class="muted">Loading…</p>
    {/if}
  </section>

  <section>
    <h2>Background work</h2>
    {#if jobs}
      <p class="small">{jobs.generating ? 'A reply is being written now; background work waits behind it.' : 'No reply is being written now.'}</p>
      <dl>
        {#each JOBS as j (j.key)}
          <dt>{j.label}</dt>
          <dd class={{ zero: jobs[j.key] === 0 }}>{n(jobs[j.key])}</dd>
        {/each}
      </dl>
    {/if}
  </section>

  <section>
    <h2>Storage</h2>
    {#if storage}
      <p class="small">Data folder: <code>{storage.folder}</code></p>
      <dl>
        <dt>Database</dt><dd>{size(storage.database_bytes)}</dd>
        <dt>Images</dt><dd>{size(storage.images.bytes)} <span class="muted">({n(storage.images.files)} files)</span></dd>
        <dt>Image archive</dt><dd>{size(storage.archive.bytes)} <span class="muted">({n(storage.archive.files)} files)</span></dd>
        <dt>Backups</dt><dd>{size(storage.backups.bytes)} <span class="muted">({n(storage.backups.files)} files)</span></dd>
        <dt>Search model</dt><dd>{size(storage.models.bytes)}</dd>
        {#each storage.accounts as a (a.id)}
          <dt>Folders of {a.handle}</dt><dd>{size(a.bytes)} <span class="muted">({n(a.files)} files: drop folder, chat files)</span></dd>
        {/each}
        <dt><b>Total</b></dt><dd><b>{size(total)}</b></dd>
      </dl>
    {/if}
  </section>

  <section>
    <h2>Backups</h2>
    <div class="row">
      <button onclick={backupNow} disabled={busy}>{busy ? 'Working…' : 'Back up the database now'}</button>
      <span class="muted small">Backups are also made before upgrades and big changes, and old ones are pruned.</span>
    </div>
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
        {#if backups.length > 20}<p class="muted small">And {backups.length - 20} older.</p>{/if}
      {:else}
        <p class="muted small">No backups yet.</p>
      {/if}
    {/if}
  </section>

  <ArchiveSection />
</div>

<style>
  .admin { padding: 16px; max-width: 760px; display: grid; gap: 22px; padding-bottom: calc(16px + var(--kb, 0px)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  h3 { margin: 0; font-size: 13px; }
  p { margin: 0; }
  section { display: grid; gap: 6px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .grow { flex: 1; }
  .small { font-size: 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  .users li { border: 1px solid var(--border); border-radius: var(--radius); padding: 8px 10px; display: grid; gap: 4px; }
  .users li.off { opacity: 0.7; }
  .tag { font-size: 11px; padding: 0 6px; border-radius: 999px; border: 1px solid var(--border); }
  .tag.warn { border-color: var(--accent); color: var(--accent); }
  .add { display: grid; gap: 6px; border-top: 1px solid var(--border); padding-top: 8px; }
  .add input:not([type='checkbox']) { flex: 1; min-width: 160px; }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 2px 16px; margin: 0; font-size: 13px; }
  dt { color: var(--muted); }
  dd { margin: 0; }
  dd.zero { color: var(--muted); }
  .backups li { display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; font-size: 13px; }
  code { word-break: break-all; }
  .error { color: var(--danger, #e66); }
</style>
