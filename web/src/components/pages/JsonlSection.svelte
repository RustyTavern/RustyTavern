<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- JSONL destination (SYS-08): off by default. When on, the server also
     writes each chat as a SillyTavern .jsonl file, for tools that read
     those. The database stays the source of truth; nothing is read back. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';

  let { active = true }: { active?: boolean } = $props();

  interface Status {
    enabled: boolean;
    folder: string | null;
    written: number;
    total: number;
  }

  const ON = 'chats.jsonl';
  const FOLDER = 'chats.jsonl_folder';

  let status = $state<Status | null>(null);
  let error = $state('');
  const on = $derived(app.userSettings[ON]?.value === true);
  const savedFolder = $derived(typeof app.userSettings[FOLDER]?.value === 'string' ? (app.userSettings[FOLDER]!.value as string) : '');
  let folder = $state('');
  let editing = $state(false);

  $effect(() => {
    if (!editing) folder = savedFolder;
  });

  async function load() {
    try {
      status = await http.get<Status>('/api/jsonl/status');
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  // While the first copies are written, show the count going up.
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

  async function setOn(v: boolean) {
    await app.setUserSetting(ON, v ? true : null);
    await load();
  }

  async function saveFolder() {
    editing = false;
    const f = folder.trim();
    await app.setUserSetting(FOLDER, f ? f : null);
    await load();
  }
</script>

<section>
  <h2>Chat files for SillyTavern</h2>
  <label class="opt">
    <input type="checkbox" checked={on} onchange={(e) => setOn(e.currentTarget.checked)} />
    Also save my chats as SillyTavern .jsonl files
  </label>
  <p class="muted">
    For tools that read SillyTavern chat files. Your chats stay in RustyTavern's database; the files are a copy, updated a few seconds after each change and paused while a reply is written. Files you edit there are not read back.
  </p>

  {#if app.me?.admin}
    <form class="row" onsubmit={(e) => (e.preventDefault(), void saveFolder())}>
      <input
        type="text"
        bind:value={folder}
        oninput={() => (editing = true)}
        placeholder="Folder (blank for the data folder's own chats folder)"
        aria-label="Folder for chat files"
        spellcheck="false"
      />
      <button type="submit" disabled={folder.trim() === savedFolder}>Save folder</button>
    </form>
    <p class="muted">
      You can point this at a SillyTavern user's chats folder. Files RustyTavern did not write are never overwritten; a chat whose name is taken gets another file name.
    </p>
  {/if}

  {#if error}
    <p class="error">{error} <button onclick={load}>Try again</button></p>
  {:else if status?.enabled}
    <p>
      {#if status.folder}Writing to <code>{status.folder}</code>.{:else}Your account name is not a plain folder name, so set a folder above.{/if}
      <span class="muted">{status.written.toLocaleString()} of {status.total.toLocaleString()} chats written.</span>
    </p>
  {/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  p { margin: 0; }
  .opt { display: flex; gap: 6px; align-items: center; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 200px; font-family: monospace; }
  code { word-break: break-all; }
  .error { color: var(--danger, #e66); }
</style>
