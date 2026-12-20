<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app } from './lib/app.svelte';
  import { watchViewport } from './lib/ui/viewport';
  import { t } from './lib/i18n/index.svelte';
  import Login from './components/Login.svelte';
  import Shell from './components/Shell.svelte';

  onMount(() => {
    const stop = watchViewport();
    void app.start();
    return stop;
  });
</script>

{#if app.phase === 'ready' || (app.phase === 'login' && app.me)}
  <Shell />
{/if}
{#if app.phase === 'login'}
  <Login />
{:else if app.phase === 'offline'}
  <div class="center">
    <p>{t('shell.start.offline')}</p>
    <p class="muted">{t('shell.start.offlineHint')}</p>
  </div>
{:else if app.phase === 'starting'}
  <div class="center muted">{t('common.state.loading')}</div>
{/if}

<style>
  .center { height: 100%; display: grid; place-content: center; text-align: center; padding: 20px; }
</style>
