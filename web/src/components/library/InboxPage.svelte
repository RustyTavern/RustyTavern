<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Import inbox (#283): cards sent from a card site by the userscript, or
     copied into the watched drop folder (#63), are imported on the server
     with no tab open. This page shows the folder, makes the token the
     script uses and lists what arrived. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onDestroy, onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { InboxItem, InboxList, InboxToken } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  let items = $state<InboxItem[] | null>(null);
  let tokenCreated = $state<number | null>(null);
  let token = $state('');
  let dropFolder = $state<string | null>(null);
  let error = $state('');
  let busy = $state(false);

  const STATUS = {
    queued: 'tags.inbox.status.queued',
    importing: 'tags.inbox.status.importing',
    imported: 'tags.inbox.status.imported',
    existing: 'tags.inbox.status.existing',
    failed: 'tags.inbox.status.failed',
  } as const;
  const SITES = {
    chub: 'tags.sites.chub',
    botbooru: 'tags.sites.botbooru',
    risu: 'tags.sites.risu',
    url: 'tags.sites.url',
    drop: 'tags.sites.drop',
  } as const;
  const status = (s: string) => (s in STATUS ? t(STATUS[s as keyof typeof STATUS]) : s);
  const site = (k: string) => (k in SITES ? t(SITES[k as keyof typeof SITES]) : k);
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
    if (tokenCreated && !await askConfirm(t('tags.inbox.newConfirm'))) return;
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

  async function copy(text = token, folder = false) {
    try {
      await navigator.clipboard.writeText(text);
      app.toast(folder ? t('tags.inbox.folderCopied') : t('tags.inbox.tokenCopied'));
    } catch {
      app.toast(t('tags.inbox.copyFailed'), 'error');
    }
  }

  const when = (s: number) => fmt.dateTime(s * 1000);
</script>

<div class="inbox">
  <section>
    <h2>{t('tags.inbox.dropTitle')}</h2>
    <p class="muted small">
      {t('tags.inbox.dropAbout')}
    </p>
    {#if dropFolder}
      <div class="row">
        <input readonly value={dropFolder} aria-label={t('tags.inbox.dropTitle')} onfocus={(e) => e.currentTarget.select()} />
        <button onclick={() => copy(dropFolder!, true)}>{t('tags.inbox.copy')}</button>
      </div>
    {:else if items}
      <p class="muted small">{t('tags.inbox.noFolder')}</p>
    {/if}
    <label class="small">
      {t('tags.inbox.after')}
      <Select
        value={dropAfter}
        options={[{ value: 'move', label: t('tags.inbox.afterMove') }, { value: 'delete', label: t('tags.inbox.afterDelete') }]}
        onchange={(v) => void app.setUserSetting(AFTER_KEY, v === 'delete' ? 'delete' : null)}
      />
    </label>
    <p class="muted small">{t('tags.inbox.notCards')}</p>
  </section>

  <section>
    <h2>{t('tags.inbox.sendTitle')}</h2>
    <p class="muted small">
      {t('tags.inbox.sendAbout')}
      <b>{t('tags.inbox.experimental')}</b> {t('tags.inbox.experimentalText')}
    </p>
    <ol class="small">
      <li>{t('tags.inbox.step1')}</li>
      <li><a href="/rustytavern-inbox.user.js" target="_blank" rel="noopener">{t('tags.inbox.step2')}</a>.</li>
      <li>{t('tags.inbox.step3', { origin: location.origin })}</li>
    </ol>
    <div class="row">
      <button onclick={makeToken} disabled={busy}>{tokenCreated ? t('tags.inbox.makeNew') : t('tags.inbox.make')}</button>
      {#if tokenCreated}<span class="muted small">{t('tags.inbox.tokenMade', { when: when(tokenCreated) })}</span>{:else}<span class="muted small">{t('tags.inbox.noToken')}</span>{/if}
    </div>
    {#if token}
      <div class="token" role="alert">
        <p class="small"><b>{t('tags.inbox.copyNow')}</b> {t('tags.inbox.copyNowText')}</p>
        <div class="row">
          <input readonly value={token} aria-label={t('tags.inbox.tokenLabel')} onfocus={(e) => e.currentTarget.select()} />
          <button onclick={() => copy()}>{t('tags.inbox.copy')}</button>
          <button onclick={() => (token = '')}>{t('tags.inbox.done')}</button>
        </div>
      </div>
    {/if}
  </section>

  <section>
    <h2>{t('tags.inbox.arrived')}</h2>
    {#if error}
      <p class="error">{error} <button class="icon" onclick={load}>{t('tags.retry')}</button></p>
    {:else if !items}
      <p class="muted">{t('common.state.loading')}</p>
    {:else if items.length === 0}
      <p class="muted">{t('tags.inbox.nothing')}</p>
    {:else}
      <ul>
        {#each items as i (i.id)}
          <li class={i.status}>
            <span class="kind">{site(i.kind)}</span>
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
              <button class="small" onclick={() => app.open({ kind: 'character', id: i.character_id! })} title={i.message ?? ''}>{t('tags.inbox.review')}</button>
            {/if}
            <span class="grow"></span>
            <span class="status small" title={i.message ?? ''}>{waiting(i) ? t('tags.inbox.changed') : status(i.status)}{i.status === 'failed' && i.message ? `: ${i.message}` : ''}</span>
            <span class="muted small">{when(i.updated_at)}</span>
          </li>
        {/each}
      </ul>
      <p class="muted small">{t('tags.inbox.kept')}</p>
    {/if}
  </section>
</div>

<style>
  .inbox { padding: 12px; max-width: 760px; margin: 0 auto; display: grid; gap: 18px; }
  section { display: grid; gap: 8px; }
  h2 { margin: 0; font-size: var(--text-xl); }
  .small { font-size: var(--text-sm); margin: 0; }
  ol { margin: 0; padding-left: 20px; display: grid; gap: 2px; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 200px; font-family: var(--mono); }
  .token { border: 1px solid var(--accent); border-radius: var(--radius); padding: 10px; display: grid; gap: 6px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 4px 0; border-bottom: 1px solid var(--border); }
  .kind { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .grow { flex: 1; }
  .rid { overflow: hidden; text-overflow: ellipsis; max-width: 50%; white-space: nowrap; }
  .link { background: none; border: none; color: var(--accent); padding: 0; cursor: pointer; font: inherit; }
  li.failed .status { color: var(--danger); }
  li.imported .status { color: var(--accent); }
</style>
