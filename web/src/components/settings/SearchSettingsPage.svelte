<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How the search finds messages. -->
<script lang="ts">
  import PageFrame from './PageFrame.svelte';
  import { app } from '../../lib/app.svelte';
  import { search } from '../../lib/chat/search.svelte';
  import { t } from '../../lib/i18n/index.svelte';
</script>

<PageFrame title={t('settings.index.page.search')}>
  <section>
    <label class="opt" data-setting="search.meaning">
      <input type="checkbox" checked={app.userSettings['search.meaning']?.value === true} onchange={(e) => app.setUserSetting('search.meaning', e.currentTarget.checked)} />
      {t('settings.page.search.meaning')}
    </label>
    <p class="muted">{t('settings.page.search.about')}</p>
    <div class="row" data-setting="search.open"><button onclick={() => search.open()}>{t('settings.page.search.open')}</button><span class="muted">{t('settings.page.search.progress')}</span></div>
  </section>
</PageFrame>
