<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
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
  <form onsubmit={submit}>
    <h1>RustyTavern</h1>
    {#if app.loginNote}<p class="error" role="alert">{app.loginNote}</p>{/if}
    {#if app.me}<p class="muted">Your session ended. Log in again to continue; your open tabs and unsent text are kept.</p>{/if}
    <label>Name <input type="text" autocomplete="username" autocapitalize="none" bind:value={handle} required /></label>
    <label>Password <input type="password" autocomplete="current-password" bind:value={password} required /></label>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button class="primary" disabled={busy}>{busy ? 'Logging in…' : 'Log in'}</button>
  </form>
</div>

<style>
  .backdrop { position: fixed; inset: 0; display: grid; place-items: center; padding: 16px; background: var(--bg); z-index: 50; }
  .backdrop.over { background: rgb(0 0 0 / 0.6); }
  form { width: min(360px, 100%); display: grid; gap: 12px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 20px; }
  h1 { margin: 0; font-size: 20px; }
  label { display: grid; gap: 4px; font-size: 13px; color: var(--muted); }
  p { margin: 0; }
</style>
