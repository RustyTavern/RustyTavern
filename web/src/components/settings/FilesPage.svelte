<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- SillyTavern support, and the copies of cards and chats kept as files. -->
<script lang="ts">
  import CardFolderSection from '../pages/CardFolderSection.svelte';
  import JsonlSection from '../pages/JsonlSection.svelte';
  import PageFrame from './PageFrame.svelte';
  import { ST_KEY, app } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
</script>

<PageFrame title={t('settings.index.page.files')}>
  <section data-setting="interop.sillytavern">
    <h2>{t('settings.page.sillytavern.title')}</h2>
    <label class="opt">
      <input type="checkbox" data-testid="st-switch" checked={app.stEnabled} onchange={(e) => app.setUserSetting(ST_KEY, e.currentTarget.checked ? null : false)} />
      {t('settings.page.sillytavern.toggle')}
    </label>
    <p class="muted">{t('settings.page.sillytavern.about')}</p>
  </section>

  <CardFolderSection />

  {#if app.stEnabled}<JsonlSection />{/if}
</PageFrame>
