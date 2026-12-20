<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Import inbox (#283): cards sent from a card site by the userscript, or
     copied into the watched drop folder (#63), are imported on the server
     with no tab open. This page shows the folder, makes the token the
     script uses and lists what arrived. -->
<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { InboxItem, InboxList, InboxToken } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';

  let items = $state<InboxItem[] | null>(null);
  let tokenCreated = $state<number | null>(null);
  let token = $state('');
  let dropFolder = $state<string | null>(null);
  let error = $state('');
  let busy = $state(false);

  const STATUS: Record<string, string> = {
    queued: 'Waiting',
    importing: 'Importing…',
    imported: 'Imported',
    existing: 'Already in your library',
    failed: 'Failed',
  };
  const SITES: Record<string, string> = { chub: 'Chub', botbooru: 'Botbooru', risu: 'RisuRealm', url: 'Link', drop: 'Folder' };
  const AFTER_KEY = 'library.drop_after';
  const dropAfter = $derived(app.userSettings[AFTER_KEY]?.value === 'delete' ? 'delete' : 'move');

  /** A dropped file's name: the inbox id is `name#hash`. */
  const fileName = (i: InboxItem) => i.remote_id.replace(/#[0-9a-f]+$/, '');
  /**
   * Dropped cards that matched one of yours but differ from it, while that
   * update still waits. Only the newest such file per character: a later
   * drop replaces the waiting update.
   */
  const waitingIds = $derived.by(() => {
    const seen = new Set<number>();
    const ids = new Set<number>();
    for (const i of items ?? []) {
      if (i.kind !== 'drop' || i.status !== 'existing' || !i.message || !i.character_id || seen.has(i.character_id)) continue;
      seen.add(i.character_id);
      if (library.updates.has(i.character_id)) ids.add(i.id);
    }
    return ids;
  });
  const waiting = (i: InboxItem) => waitingIds.has(i.id);

  async function load() {
    try {
      const r = await http.get<InboxList>('/api/inbox');
      items = r.items;
      tokenCreated = r.token_created;
      dropFolder = r.drop_folder ?? null;
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  // Cards arrive from another site at any time: refresh on character
  // events, and poll slowly while this page is visible as a fallback.
  let timer: ReturnType<typeof setInterval> | undefined;
  let stopEvents: (() => void) | undefined;

  onMount(() => {
    void load();
    void library.ensure().catch(() => undefined);
    stopEvents = app.onAnyEvent((e) => {
      if (e.kind === 'character') void load();
    });
    timer = setInterval(() => {
      if (document.visibilityState === 'visible') void load();
    }, 5000);
  });
  onDestroy(() => {
    stopEvents?.();
    clearInterval(timer);
  });

  async function makeToken() {
    if (tokenCreated && !confirm('Make a new token? The old one stops working, so the userscript needs the new one.')) return;
    busy = true;
    try {
      token = (await http.post<InboxToken>('/api/inbox/token', {})).token;
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function copy(text = token, what = 'Token') {
    try {
      await navigator.clipboard.writeText(text);
      app.toast(`${what} copied.`);
    } catch {
      app.toast('Could not copy. Select the token and copy it by hand.', 'error');
    }
  }

  const when = (s: number) => new Date(s * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
</script>

<div class="inbox">
  <section>
    <h2>Drop folder</h2>
    <p class="muted small">
      Copy card files (PNG, JSON, CHARX or WebP) into this folder on the computer running RustyTavern and they are imported within a few seconds. A card you already have is matched instead of added twice; if it changed, the changes wait as an update on that character.
    </p>
    {#if dropFolder}
      <div class="row">
        <input readonly value={dropFolder} aria-label="Drop folder" onfocus={(e) => e.currentTarget.select()} />
        <button onclick={() => copy(dropFolder!, 'Folder path')}>Copy</button>
      </div>
    {:else if items}
      <p class="muted small">Your account name is not a plain folder name, so it has no drop folder.</p>
    {/if}
    <label class="small">
      After a file is imported,
      <select value={dropAfter} onchange={(e) => void app.setUserSetting(AFTER_KEY, e.currentTarget.value === 'delete' ? 'delete' : null)}>
        <option value="move">move it to the imported folder inside</option>
        <option value="delete">delete it</option>
      </select>
    </label>
    <p class="muted small">Files that are not cards are left alone; a file too large to be a card goes to the failed folder.</p>
  </section>

  <section>
    <h2>Send cards from a card site</h2>
    <p class="muted small">
      A userscript adds a "Send to RustyTavern" button on Botbooru, Chub and RisuRealm card pages. The card is imported here on the server, even with no RustyTavern tab open, and cards you already have are marked on those sites.
      <b>Experimental:</b> the userscript has not been tried on the live sites yet.
    </p>
    <ol class="small">
      <li>Install a userscript manager such as Tampermonkey or Violentmonkey.</li>
      <li><a href="/rustytavern-inbox.user.js" target="_blank" rel="noopener">Install the RustyTavern userscript</a>.</li>
      <li>Make a token below, then in the script's menu set this server's address ({location.origin}) and paste the token.</li>
    </ol>
    <div class="row">
      <button onclick={makeToken} disabled={busy}>{tokenCreated ? 'Make a new token' : 'Make a token'}</button>
      {#if tokenCreated}<span class="muted small">Current token made {when(tokenCreated)}.</span>{:else}<span class="muted small">No token yet.</span>{/if}
    </div>
    {#if token}
      <div class="token" role="alert">
        <p class="small"><b>Copy this token now.</b> It is shown only once. Anyone with it can add cards to your inbox, so keep it to your userscript.</p>
        <div class="row">
          <input readonly value={token} aria-label="Inbox token" onfocus={(e) => e.currentTarget.select()} />
          <button onclick={() => copy()}>Copy</button>
          <button onclick={() => (token = '')}>Done</button>
        </div>
      </div>
    {/if}
  </section>

  <section>
    <h2>Arrived</h2>
    {#if error}
      <p class="error">{error} <button class="icon" onclick={load}>Retry</button></p>
    {:else if !items}
      <p class="muted">Loading…</p>
    {:else if items.length === 0}
      <p class="muted">Nothing yet. Cards sent with the userscript or dropped in the folder show up here.</p>
    {:else}
      <ul>
        {#each items as i (i.id)}
          <li class={i.status}>
            <span class="kind">{SITES[i.kind] ?? i.kind}</span>
            {#if i.character_id && (i.status === 'imported' || i.status === 'existing')}
              <button class="link" onclick={() => app.open({ kind: 'character', id: i.character_id! })}>
                {library.byId(i.character_id)?.name ?? i.remote_id}
              </button>
            {:else if i.kind === 'drop'}
              <span class="rid">{fileName(i)}</span>
            {:else}
              <a href={i.url} target="_blank" rel="noopener noreferrer" class="rid">{i.remote_id}</a>
            {/if}
            {#if waiting(i)}
              <button class="small" onclick={() => app.open({ kind: 'character', id: i.character_id! })} title={i.message ?? ''}>Review the update</button>
            {/if}
            <span class="grow"></span>
            <span class="status small" title={i.message ?? ''}>{waiting(i) ? 'Matched; it changed' : (STATUS[i.status] ?? i.status)}{i.status === 'failed' && i.message ? `: ${i.message}` : ''}</span>
            <span class="muted small">{when(i.updated_at)}</span>
          </li>
        {/each}
      </ul>
      <p class="muted small">Finished items are kept for 30 days.</p>
    {/if}
  </section>
</div>

<style>
  .inbox { padding: 12px; max-width: 760px; margin: 0 auto; display: grid; gap: 18px; }
  section { display: grid; gap: 8px; }
  h2 { margin: 0; font-size: 16px; }
  .small { font-size: 12px; margin: 0; }
  ol { margin: 0; padding-left: 20px; display: grid; gap: 2px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 200px; font-family: monospace; }
  .token { border: 1px solid var(--accent); border-radius: var(--radius); padding: 10px; display: grid; gap: 6px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 4px 0; border-bottom: 1px solid var(--border); }
  .kind { font-size: 11px; padding: 1px 6px; border-radius: 999px; border: 1px solid var(--border); }
  .grow { flex: 1; }
  .rid { overflow: hidden; text-overflow: ellipsis; max-width: 50%; white-space: nowrap; }
  .link { background: none; border: none; color: var(--accent); padding: 0; cursor: pointer; font: inherit; }
  li.failed .status { color: var(--danger); }
  li.imported .status { color: var(--accent); }
</style>
