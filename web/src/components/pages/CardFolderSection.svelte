<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- PNG folder mirror (LIB-14): off by default. When on, the server also
     keeps each character as a PNG card in a folder; nothing is read back.
     Ticking the box only opens a confirmation that names the folder, the
     number of cards and the space they need; nothing is written until
     Start writing. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { bytes } from '../../lib/ui/size';
  import { modal } from '../../lib/ui/modal.svelte';
  import { around, fmt, t } from '../../lib/i18n/index.svelte';

  let { active = true }: { active?: boolean } = $props();

  interface Status {
    enabled: boolean;
    /** The folder in use; null while off. */
    folder: string | null;
    /** Where files go when no folder is chosen; null if the account name is not a plain folder name. */
    default_folder: string | null;
    can_choose_folder: boolean;
    written: number;
    total: number;
    last_written_at: number | null;
    problem: 'folder_missing' | 'in_drop_folder' | 'disk_full' | 'some_cards' | null;
  }

  const ON = 'library.folder';
  const FOLDER = 'library.folder_path';

  const PROBLEMS = {
    folder_missing: 'settings.cardFolder.problem.folderMissing',
    in_drop_folder: 'settings.cardFolder.problem.inDropFolder',
    disk_full: 'settings.cardFolder.problem.diskFull',
    some_cards: 'settings.cardFolder.problem.someCards',
  } as const;

  let status = $state<Status | null>(null);
  let error = $state('');
  const on = $derived(app.userSettings[ON]?.value === true);
  const savedFolder = $derived(typeof app.userSettings[FOLDER]?.value === 'string' ? (app.userSettings[FOLDER]!.value as string) : '');

  // The confirmation step.
  let space = $state<number | null>(null);
  let confirming = $state(false);
  let folder = $state('');
  let starting = $state(false);
  let startError = $state('');
  let startBtn: HTMLButtonElement | undefined = $state();
  const target = $derived(folder.trim() || status?.default_folder || '');
  // Text around the folder path, which shows as code.
  const writingTo = $derived(around('settings.cardFolder.writingTo', 'folder', { folder: '' }));
  const willWrite = $derived(around('settings.cardFolder.willWrite', 'folder', { count: status?.total ?? 0, folder: '' }));

  async function load() {
    try {
      status = await http.get<Status>('/api/card-folder/status');
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  // While files are behind, show the count moving.
  $effect(() => {
    if (!active) return;
    void on;
    void savedFolder;
    void load();
    const timer = setInterval(() => {
      if (on && status && status.written < status.total) void load();
    }, 3000);
    return () => clearInterval(timer);
  });

  // An edit makes a card's file stale; reload so the count says so.
  $effect(() => {
    if (!active || !on) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = app.onAnyEvent(() => {
      clearTimeout(timer);
      timer = setTimeout(() => void load(), 500);
    });
    return () => (off(), clearTimeout(timer));
  });

  $effect(() => {
    if (confirming) startBtn?.focus();
  });

  async function ask() {
    await load();
    if (error) return;
    try {
      space = (await http.get<{ bytes: number }>('/api/card-folder/space')).bytes;
    } catch (e) {
      error = errText(e);
      return;
    }
    folder = savedFolder;
    startError = '';
    confirming = true;
  }

  async function start() {
    starting = true;
    startError = '';
    try {
      status = await http.post<Status>('/api/card-folder/start', { op_id: newOpId(), folder: folder.trim() });
      confirming = false;
    } catch (e) {
      startError = errText(e);
    } finally {
      starting = false;
    }
  }

  async function stop() {
    await app.setUserSetting(ON, null);
    await load();
  }

  function when(secs: number): string {
    return fmt.dateTime(secs * 1000);
  }
</script>

<section data-setting="card_folder">
  <h2>{t('settings.cardFolder.title')}</h2>
  <label class="opt">
    <input
      type="checkbox"
      checked={on || confirming}
      onchange={(e) => {
        const box = e.currentTarget;
        if (!box.checked) void stop();
        // Nothing to confirm when the question could not be asked.
        else void ask().then(() => (box.checked = on || confirming));
      }}
    />
    {t('settings.cardFolder.toggle')}
  </label>
  <p class="muted">{t('settings.cardFolder.about')}</p>

  {#if error}
    <p class="error">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
  {:else if status?.enabled}
    <p>{writingTo[0]}<code>{status.folder}</code>{writingTo[1]}</p>
    {#if status.problem}<p class="error">{t(PROBLEMS[status.problem])}</p>{/if}
    <p class="muted">
      {status.last_written_at
        ? t('settings.cardFolder.progressLast', { written: status.written, count: status.total, when: when(status.last_written_at) })
        : t('settings.cardFolder.progress', { written: status.written, count: status.total })}
    </p>
    {#if status.can_choose_folder || status.problem === 'folder_missing'}
      <div class="row"><button onclick={ask}>{t('settings.cardFolder.changeFolder')}</button></div>
    {/if}
  {/if}
</section>

{#if confirming && status}
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="card-folder-q" {@attach modal(() => (confirming = false))}>
    <form class="dialog" onsubmit={(e) => (e.preventDefault(), void start())}>
      <h3 id="card-folder-q">{t('settings.cardFolder.dialogTitle')}</h3>
      {#if status.can_choose_folder}
        <label class="field">
          {t('settings.cardFolder.folder')}
          <input
            type="text"
            bind:value={folder}
            placeholder={status.default_folder ?? t('settings.cardFolder.folderPlaceholder')}
            spellcheck="false"
          />
        </label>
        <p class="muted">{t('settings.cardFolder.folderHelp')}</p>
      {/if}
      {#if target}
        <p>{willWrite[0]}<code>{target}</code>{willWrite[1]}</p>
        {#if space !== null}<p>{t('settings.cardFolder.space', { size: bytes(space) })}</p>{/if}
      {:else}
        <p class="error">{t('settings.cardFolder.noFolder')}</p>
      {/if}
      {#if startError}<p class="error">{startError}</p>{/if}
      <div class="row">
        <button bind:this={startBtn} type="submit" class="primary" disabled={!target || starting}>{t('settings.cardFolder.start')}</button>
        <button type="button" onclick={() => (confirming = false)}>{t('common.action.cancel')}</button>
      </div>
    </form>
  </div>
{/if}

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  h3 { margin: 0; font-size: var(--text-base); }
  p { margin: 0; }
  .opt { display: flex; gap: 6px; align-items: center; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .field { display: grid; gap: 4px; }
  .field input { font-family: var(--mono); }
  code { word-break: break-all; }
  .error { color: var(--danger); }
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 35; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(520px, 100%); display: grid; gap: 10px; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
