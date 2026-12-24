<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app } from './lib/app.svelte';
  import { watchViewport } from './lib/ui/viewport';
  import { t } from './lib/i18n/index.svelte';
  import { applyCustomCss, applyLook, customCssOff } from './lib/theme/look.svelte';
  import { CSS_KEY, lookOf } from './lib/theme/themes';
  import { extensionsOff } from './lib/ext/off';
  import Login from './components/Login.svelte';
  import UnsentList from './components/chat/UnsentList.svelte';
  import { unsent } from './lib/chat/unsent.svelte';
  import { registry } from './lib/ext/registry.svelte';
  import Shell from './components/Shell.svelte';

  onMount(() => {
    const stop = watchViewport();
    void app.start();
    return stop;
  });

  // Settings events from other tabs land in userSettings, so both follow them.
  $effect(() => {
    if (app.settingsLoaded) applyLook(lookOf(app.userSettings));
  });
  // Extensions come after everything else, and not at all in safe mode.
  $effect(() => {
    if (app.phase === 'ready' && app.customCssAllowed && !extensionsOff) void import('./lib/ext/host.svelte').then((m) => m.host.start());
  });
  $effect(() => {
    const css = app.userSettings[CSS_KEY]?.value;
    applyCustomCss(app.customCssAllowed && !customCssOff && typeof css === 'string' ? css : '');
  });
</script>

{#if app.phase === 'ready' || (app.phase === 'login' && app.me)}
  <Shell />
{/if}
{#if registry.handover}
  {#await import('./components/ext/SaveCard.svelte') then { default: SaveCard }}
    <SaveCard from={registry.handover} />
  {/await}
{/if}
{#if app.phase === 'login'}
  <Login />
{:else if app.phase === 'offline'}
  <div class="center">
    <p>{t('shell.start.offline')}</p>
    <p class="muted">{t('shell.start.offlineHint')}</p>
    {#if unsent.messages.length}
      <section class="unsent" aria-labelledby="start-unsent">
        <h2 id="start-unsent">{t('chat.unsent.title')}</h2>
        <UnsentList />
      </section>
    {/if}
  </div>
{:else if app.phase === 'starting'}
  <div class="center muted">{t('common.state.loading')}</div>
{/if}

<style>
  .center { height: 100%; display: grid; place-content: center; text-align: center; padding: 20px; }
  .unsent { width: min(560px, 100%); margin: 16px auto 0; max-height: 60vh; overflow-y: auto; }
  .unsent h2 { font-size: var(--text-xl); }
</style>
