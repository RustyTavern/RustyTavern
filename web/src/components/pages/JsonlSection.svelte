<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- JSONL destination (SYS-08): off by default. When on, the server also
     writes each chat as a SillyTavern .jsonl file, for tools that read
     those. The database stays the source of truth; nothing is read back.
     Ticking the box only opens a confirmation that names the folder and the
     number of chats; nothing is written until Start writing (#364). -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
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
  }

  const ON = 'chats.jsonl';
  const FOLDER = 'chats.jsonl_folder';

  let status = $state<Status | null>(null);
  let error = $state('');
  const on = $derived(app.userSettings[ON]?.value === true);
  const savedFolder = $derived(typeof app.userSettings[FOLDER]?.value === 'string' ? (app.userSettings[FOLDER]!.value as string) : '');

  // The confirmation step.
  let confirming = $state(false);
  let folder = $state('');
  let starting = $state(false);
  let startError = $state('');
  let startBtn: HTMLButtonElement | undefined = $state();
  const target = $derived(folder.trim() || status?.default_folder || '');
  // Text around the folder path, which shows as code.
  const writingTo = $derived(around('settings.jsonl.writingTo', 'folder', { folder: '' }));
  const willWrite = $derived(around('settings.jsonl.willWrite', 'folder', { count: status?.total ?? 0, folder: '' }));

  async function load() {
    try {
      status = await http.get<Status>('/api/jsonl/status');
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

  // A message or reply makes a chat's file stale; reload so the count says so.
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
    folder = savedFolder;
    startError = '';
    confirming = true;
  }

  async function start() {
    starting = true;
    startError = '';
    try {
      status = await http.post<Status>('/api/jsonl/start', { op_id: newOpId(), folder: folder.trim() });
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

<section data-setting="jsonl">
  <h2>{t('settings.jsonl.title')}</h2>
  <label class="opt">
    <input
      type="checkbox"
      checked={on || confirming}
      onchange={(e) => {
        if (e.currentTarget.checked) void ask();
        else void stop();
      }}
    />
    {t('settings.jsonl.toggle')}
  </label>
  <p class="muted">{t('settings.jsonl.about')}</p>

  {#if error}
    <p class="error">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
  {:else if status?.enabled}
    <p>{writingTo[0]}<code>{status.folder}</code>{writingTo[1]}</p>
    <p class="muted">
      {status.last_written_at
        ? t('settings.jsonl.progressLast', { written: status.written, count: status.total, when: when(status.last_written_at) })
        : t('settings.jsonl.progress', { written: status.written, count: status.total })}
    </p>
    {#if status.can_choose_folder}
      <div class="row"><button onclick={ask}>{t('settings.jsonl.changeFolder')}</button></div>
    {/if}
  {/if}
</section>

{#if confirming && status}
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="jsonl-q" {@attach modal(() => (confirming = false))}>
    <form class="dialog" onsubmit={(e) => (e.preventDefault(), void start())}>
      <h3 id="jsonl-q">{t('settings.jsonl.dialogTitle')}</h3>
      {#if status.can_choose_folder}
        <label class="field">
          {t('settings.jsonl.folder')}
          <input
            type="text"
            bind:value={folder}
            placeholder={status.default_folder ?? t('settings.jsonl.folderPlaceholder')}
            spellcheck="false"
          />
        </label>
        <p class="muted">{t('settings.jsonl.folderHelp')}</p>
      {/if}
      {#if target}
        <p>{willWrite[0]}<code>{target}</code>{willWrite[1]}</p>
      {:else}
        <p class="error">{t('settings.jsonl.noFolder')}</p>
      {/if}
      {#if startError}<p class="error">{startError}</p>{/if}
      <div class="row">
        <button bind:this={startBtn} type="submit" class="primary" disabled={!target || starting}>{t('settings.jsonl.start')}</button>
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
