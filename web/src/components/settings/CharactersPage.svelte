<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Card versions, update checks and the way to the clean up. -->
<script lang="ts">
  import PageFrame from './PageFrame.svelte';
  import { app } from '../../lib/app.svelte';
  import { around, t } from '../../lib/i18n/index.svelte';
  import { CHECK_DAYS } from '../../lib/settings/stored';
  import { opens } from '../../lib/settings/opens';

  const checkEvery = $derived(around('settings.page.library.checkEvery', 'input', { input: '' }));
</script>

<PageFrame title={t('settings.index.page.characters')}>
  <section>
    <label class="opt" data-setting="library.follow_latest">
      <input type="checkbox" checked={app.userSettings['library.follow_latest']?.value === true} onchange={(e) => app.setUserSetting('library.follow_latest', e.currentTarget.checked)} />
      {t('settings.page.library.followLatest')}
    </label>
    <p class="muted">{t('settings.page.library.followAbout')}</p>
    <label class="opt" data-setting="library.check_interval_days">
      {checkEvery[0]}
      <input
        type="number"
        min="1"
        step="1"
        style="width: 64px"
        value={Number(app.userSettings['library.check_interval_days']?.value ?? CHECK_DAYS) || CHECK_DAYS}
        onchange={(e) => {
          const v = Math.round(Number(e.currentTarget.value));
          if (Number.isFinite(v) && v >= 1) void app.setUserSetting('library.check_interval_days', v);
        }}
      />
      {checkEvery[1]}
    </label>
    <p class="muted">{t('settings.page.library.checkAbout')}</p>
    <div class="row" data-setting="library.cleanup"><button {...opens('cleanup')}>{t('settings.page.library.cleanup')}</button></div>
    <p class="muted">{t('settings.page.library.cleanupAbout')}</p>
  </section>
</PageFrame>
