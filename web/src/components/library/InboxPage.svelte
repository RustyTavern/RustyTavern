<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Import inbox (#283): cards sent from a card site by the userscript are
     imported on the server, with no tab open. This page makes the token the
     script uses and shows what arrived. -->
<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { InboxItem, InboxList, InboxToken } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';

  let items = $state<InboxItem[] | null>(null);
  let tokenCreated = $state<number | null>(null);
  let token = $state('');
  let error = $state('');
  let busy = $state(false);

  const STATUS: Record<string, string> = {
    queued: 'Waiting',
    importing: 'Importing…',
    imported: 'Imported',
    existing: 'Already in your library',
    failed: 'Failed',
  };
  const SITES: Record<string, string> = { chub: 'Chub', botbooru: 'Botbooru', risu: 'RisuRealm', url: 'Link' };

  async function load() {
    try {
      const r = await http.get<InboxList>('/api/inbox');
      items = r.items;
      tokenCreated = r.token_created;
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

  async function copy() {
    try {
      await navigator.clipboard.writeText(token);
      app.toast('Token copied.');
    } catch {
      app.toast('Could not copy. Select the token and copy it by hand.', 'error');
    }
  }

  const when = (s: number) => new Date(s * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
</script>

<div class="inbox">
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
          <button onclick={copy}>Copy</button>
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
      <p class="muted">Nothing yet. Cards sent with the userscript show up here.</p>
    {:else}
      <ul>
        {#each items as i (i.id)}
          <li class={i.status}>
            <span class="kind">{SITES[i.kind] ?? i.kind}</span>
            {#if i.character_id && (i.status === 'imported' || i.status === 'existing')}
              <button class="link" onclick={() => app.open({ kind: 'character', id: i.character_id! })}>
                {library.byId(i.character_id)?.name ?? i.remote_id}
              </button>
            {:else}
              <a href={i.url} target="_blank" rel="noopener noreferrer" class="rid">{i.remote_id}</a>
            {/if}
            <span class="grow"></span>
            <span class="status small" title={i.message ?? ''}>{STATUS[i.status] ?? i.status}{i.status === 'failed' && i.message ? `: ${i.message}` : ''}</span>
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
