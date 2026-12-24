<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { choose, problemText, status, unencrypted, type Status } from './api';

  let address = $state('');
  let error = $state('');
  /** What the program is doing for us; it replaces this page when done. */
  let busy = $state<'server' | 'local' | null>(null);
  let using = $state<Status['using']>('local');

  $effect(() => {
    void status().then(
      (s) => {
        address = s.address ?? '';
        using = s.using;
        error = s.problem ? problemText(s.problem) : '';
      },
      () => (error = t('connect.problem.closed')),
    );
  });

  async function pick(what: 'server' | 'local') {
    busy = what;
    error = '';
    const failed = await choose(what === 'server' ? address : null);
    // On success the page stays busy until the window moves on.
    if (failed === null) return;
    error = failed;
    busy = null;
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    void pick('server');
  }
</script>

<main>
  <div class="card">
    <h1>{t('connect.title')}</h1>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <form onsubmit={submit}>
      <h2>{t('connect.server.title')}</h2>
      <p class="muted">{t('connect.server.about')}</p>
      <label>{t('connect.server.address')}
        <input type="text" inputmode="url" autocapitalize="none" autocomplete="off" spellcheck="false" placeholder="http://192.168.1.20:8800" bind:value={address} required disabled={busy !== null} /><!-- i18n-ignore: an address -->
      </label>
      {#if unencrypted(address)}<p class="note" role="status">{t('connect.server.unencrypted')}</p>{/if}
      <button class="primary" disabled={busy !== null}>{busy === 'server' ? t('connect.server.busy') : t('connect.server.connect')}</button>
    </form>
    <section>
      <h2>{t('connect.local.title')}</h2>
      <p class="muted">{t('connect.local.about')}</p>
      <button disabled={busy !== null} onclick={() => pick('local')}>
        {busy === 'local' ? t('connect.local.busy') : using === 'local' ? t('connect.local.back') : t('connect.local.use')}
      </button>
    </section>
  </div>
</main>

<style>
  main { height: 100%; overflow-y: auto; display: grid; place-items: center; padding: 16px; }
  .card { width: min(460px, 100%); display: grid; gap: 16px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 20px; }
  form, section { display: grid; gap: 10px; }
  section { border-top: 1px solid var(--border); padding-top: 16px; }
  h1 { margin: 0; font-size: var(--text-3xl); }
  h2 { margin: 0; font-size: var(--text-xl); }
  p { margin: 0; overflow-wrap: anywhere; }
  label { display: grid; gap: 4px; font-size: var(--text-md); color: var(--muted); }
  input { width: 100%; color: var(--text); font-size: var(--text-base); }
  .note { background: var(--warn-bg); border-radius: var(--radius-sm); padding: 8px 10px; font-size: var(--text-md); }
</style>
