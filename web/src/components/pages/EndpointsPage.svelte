<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { Approval, ApproveEndpoint, RevokeEndpoint } from '../../lib/api/types';
  import { SITE_PREFIX, siteName } from '../../lib/chat/media';
  import { t } from '../../lib/i18n/index.svelte';

  const sites = $derived(
    Object.keys(app.userSettings)
      .filter((k) => k.startsWith(SITE_PREFIX) && app.userSettings[k]?.value === true)
      .sort(),
  );

  let list = $state<Approval[]>([]);
  let url = $state('');
  let allUsers = $state(false);
  let error = $state('');
  let busy = $state(false);

  async function load() {
    try {
      list = await http.get<Approval[]>('/api/endpoints');
    } catch (e) {
      error = errText(e);
    }
  }
  onMount(load);

  async function approve(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = '';
    const body: ApproveEndpoint = { op_id: newOpId(), url, all_users: allUsers };
    try {
      await http.post('/api/endpoints/approve', body);
      url = '';
      await load();
    } catch (err) {
      // The server explains internal or forbidden addresses in its message.
      error = err instanceof ApiError ? err.message : errText(err);
    } finally {
      busy = false;
    }
  }

  async function revoke(a: Approval) {
    const body: RevokeEndpoint = { op_id: newOpId(), origin: a.origin, all_users: a.all_users };
    try {
      await http.post('/api/endpoints/revoke', body);
      await load();
    } catch (err) {
      app.toast(errText(err), 'error');
    }
  }
</script>

<div class="ep">
  <h1>{t('settings.index.page.endpoints')}</h1>
  <p class="muted">{t('settings.endpoints.intro')}</p>
  <form onsubmit={approve} data-setting="endpoints.approve">
    <input type="url" placeholder="http://127.0.0.1:5001" bind:value={url} required aria-label={t('settings.endpoints.address')} /> <!-- i18n-ignore: an example address -->
    {#if app.me?.admin}<label><input type="checkbox" bind:checked={allUsers} /> {t('settings.endpoints.everyAccount')}</label>{/if}
    <button class="primary" disabled={busy}>{t('settings.endpoints.approve')}</button>
  </form>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <ul>
    {#each list as a (a.origin + a.all_users)}
      <li>
        <code>{a.origin}</code>
        <span class="muted">{t(a.all_users ? (a.by_admin ? 'settings.endpoints.forEveryoneByAdmin' : 'settings.endpoints.forEveryone') : a.by_admin ? 'settings.endpoints.forYouByAdmin' : 'settings.endpoints.forYou')}</span>
        <button class="danger" onclick={() => revoke(a)}>{t('settings.endpoints.remove')}</button>
      </li>
    {:else}
      <li class="muted">{t('settings.endpoints.empty')}</li>
    {/each}
  </ul>
  <h2 data-setting="endpoints.media">{t('settings.endpoints.media')}</h2>
  <p class="muted">{t('settings.endpoints.mediaIntro')}</p>
  <ul>
    {#each sites as key (key)}
      <li>
        <code>{siteName(key)}</code>
        <button class="danger" onclick={() => app.setUserSetting(key, null)}>{t('settings.endpoints.remove')}</button>
      </li>
    {:else}
      <li class="muted">{t('settings.endpoints.mediaEmpty')}</li>
    {/each}
  </ul>
</div>

<style>
  .ep { padding: 16px; max-width: 720px; }
  h1 { margin: 0 0 4px; font-size: var(--text-4xl); }
  h2 { margin: 24px 0 4px; font-size: var(--text-xl); }
  form { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin: 12px 0; }
  form input[type='url'] { flex: 1; min-width: 220px; }
  ul { list-style: none; padding: 0; display: grid; gap: 6px; }
  li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 8px 10px; flex-wrap: wrap; }
  li code { flex: 1; }
</style>
