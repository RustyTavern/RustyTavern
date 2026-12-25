<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How the app behaves around the chats: notifications, tabs and dialogs. -->
<script lang="ts">
  import WindowSection from '../pages/WindowSection.svelte';
  import PageFrame from './PageFrame.svelte';
  import { app } from '../../lib/app.svelte';
  import { unread } from '../../lib/chat/unread.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { windowEngine } from '../../lib/settings/window';

  let notifyNote = $state('');
  async function toggleNotify(on: boolean) {
    const now = await unread.setNotify(on);
    notifyNote = on && !now ? t('settings.page.replies.refused') : '';
  }

  const outsideModes = $derived([
    ['smart', t('settings.page.display.outside.smart')],
    ['always', t('settings.page.display.outside.always')],
    ['never', t('settings.page.display.outside.never')],
  ] as const);
</script>

<PageFrame title={t('settings.index.page.tabs')}>
  <section data-setting="notify">
    <h2>{t('settings.page.replies.title')}</h2>
    <p class="muted">{t('settings.page.replies.about')}</p>
    {#if unread.notifySupported}
      <label class="opt" data-setting="notify.desktop">
        <input type="checkbox" checked={unread.notify} disabled={unread.notifyBlocked && !unread.notify} onchange={(e) => toggleNotify(e.currentTarget.checked)} />
        {t('settings.page.replies.notify')}
      </label>
      {#if unread.notifyBlocked}<p class="muted small">{t('settings.page.replies.blocked')}</p>{/if}
      {#if notifyNote}<p class="error small">{notifyNote}</p>{/if}
    {/if}
  </section>

  <section data-setting="ui.tab_mode">
    <h2>{t('settings.page.tabs.title')}</h2>
    <p class="muted">{t('settings.page.tabs.about')}</p>
    <label class="opt"><input type="radio" name="tabmode" checked={app.tabMode === 'in_app'} onchange={() => app.setUserSetting('ui.tab_mode', 'in_app')} /> {t('settings.page.tabs.inApp')}</label>
    <label class="opt"><input type="radio" name="tabmode" checked={app.tabMode === 'browser'} onchange={() => app.setUserSetting('ui.tab_mode', 'browser')} /> {t('settings.page.tabs.browser')}</label>
  </section>

  <fieldset data-setting="ui.dialog_click_outside">
    <legend>{t('settings.page.display.outside.title')}</legend>
    {#each outsideModes as [m, label] (m)}
      <label class="opt"><input type="radio" name="outside" checked={app.dialogClickOutside === m} onchange={() => app.setUserSetting('ui.dialog_click_outside', m)} /> {label}</label>
    {/each}
  </fieldset>

  {#if windowEngine && app.me?.admin}<WindowSection drawn={windowEngine} />{/if}
</PageFrame>

<style>
  fieldset { border: none; padding: 0; margin: 0; min-width: 0; }
  legend { padding: 0; margin-bottom: 6px; font-weight: 600; }
</style>
