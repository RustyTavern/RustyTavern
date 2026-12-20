<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- JSONL destination (SYS-08): off by default. When on, the server also
     writes each chat as a SillyTavern .jsonl file, for tools that read
     those. The database stays the source of truth; nothing is read back.
     Ticking the box only opens a confirmation that names the folder and the
     number of chats; nothing is written until Start writing (#364). -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { closable } from '../../lib/ui/back.svelte';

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
    const t = setInterval(() => {
      if (on && status && status.written < status.total) void load();
    }, 3000);
    return () => clearInterval(t);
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
    return new Date(secs * 1000).toLocaleString();
  }
</script>

<section>
  <h2>Chat files for SillyTavern</h2>
  <label class="opt">
    <input
      type="checkbox"
      checked={on || confirming}
      onchange={(e) => {
        if (e.currentTarget.checked) void ask();
        else void stop();
      }}
    />
    Also save my chats as SillyTavern .jsonl files
  </label>
  <p class="muted">
    For tools that read SillyTavern chat files. Your chats stay in RustyTavern's database; the files are a copy, updated a few seconds after each change and paused while a reply is written. Files you edit there are not read back.
  </p>

  {#if error}
    <p class="error">{error} <button onclick={load}>Try again</button></p>
  {:else if status?.enabled}
    <p>Writing to <code>{status.folder}</code>.</p>
    <p class="muted">
      {status.written.toLocaleString()} of {status.total.toLocaleString()} chats up to date{#if status.last_written_at}, last file written {when(status.last_written_at)}{/if}.
    </p>
    {#if status.can_choose_folder}
      <div class="row"><button onclick={ask}>Change folder…</button></div>
    {/if}
  {/if}
</section>

{#if confirming && status}
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="jsonl-q" {@attach closable(() => (confirming = false))}>
    <form class="dialog" onsubmit={(e) => (e.preventDefault(), void start())}>
      <h3 id="jsonl-q">Write chat files</h3>
      {#if status.can_choose_folder}
        <label class="field">
          Folder
          <input
            type="text"
            bind:value={folder}
            placeholder={status.default_folder ?? 'Full path of a folder'}
            spellcheck="false"
          />
        </label>
        <p class="muted">Leave empty for the data folder's own chats folder. You can point this at a SillyTavern user's chats folder: files RustyTavern did not write are never overwritten, and a chat whose name is taken gets another file name.</p>
      {/if}
      {#if target}
        <p>
          {status.total.toLocaleString()}
          {status.total === 1 ? 'chat' : 'chats'} will be written to <code>{target}</code>, then kept up to date.
        </p>
      {:else}
        <p class="error">Your account name is not a plain folder name, so the files need a folder. Ask an admin to set this up.</p>
      {/if}
      {#if startError}<p class="error">{startError}</p>{/if}
      <div class="row">
        <button bind:this={startBtn} type="submit" class="primary" disabled={!target || starting}>Start writing</button>
        <button type="button" onclick={() => (confirming = false)}>Cancel</button>
      </div>
    </form>
  </div>
{/if}

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  h3 { margin: 0; font-size: 15px; }
  p { margin: 0; }
  .opt { display: flex; gap: 6px; align-items: center; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .field { display: grid; gap: 4px; }
  .field input { font-family: monospace; }
  code { word-break: break-all; }
  .error { color: var(--danger, #e66); }
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 35; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(520px, 100%); display: grid; gap: 10px; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
