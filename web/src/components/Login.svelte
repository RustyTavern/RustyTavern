<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { app, errText } from '../lib/app.svelte';

  let handle = $state('');
  let password = $state('');
  let busy = $state(false);
  let error = $state('');

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = '';
    try {
      await app.login(handle, password);
      password = '';
    } catch (err) {
      error = errText(err);
    } finally {
      busy = false;
    }
  }
</script>

<!-- Shown over the app when a session ends, so nothing open is lost. -->
<div class={['backdrop', { over: !!app.me }]}>
  <form data-credential onsubmit={submit}>
    <h1>RustyTavern</h1><!-- i18n-ignore: product name -->
    {#if app.loginNote}<p class="error" role="alert">{app.loginNote}</p>{/if}
    {#if app.me}<p class="muted">{t('shell.login.sessionEnded')}</p>{/if}
    <label>{t('shell.login.name')} <input type="text" autocomplete="username" autocapitalize="none" bind:value={handle} required /></label>
    <label>{t('shell.login.password')} <input type="password" autocomplete="current-password" bind:value={password} required /></label>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button class="primary" disabled={busy}>{busy ? t('shell.login.busy') : t('shell.login.submit')}</button>
  </form>
</div>

<style>
  .backdrop { position: fixed; inset: 0; display: grid; place-items: center; padding: 16px; background: var(--bg); z-index: 50; }
  .backdrop.over { background: var(--scrim); }
  form { width: min(360px, 100%); display: grid; gap: 12px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 20px; }
  h1 { margin: 0; font-size: var(--text-3xl); }
  label { display: grid; gap: 4px; font-size: var(--text-md); color: var(--muted); }
  p { margin: 0; }
</style>
