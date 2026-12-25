<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Who is signed in here, and the devices paired with the account. -->
<script lang="ts">
  import DevicesSection from '../pages/DevicesSection.svelte';
  import PageFrame from './PageFrame.svelte';
  import { app } from '../../lib/app.svelte';
  import { around, t } from '../../lib/i18n/index.svelte';

  const signedIn = $derived(
    app.me?.admin
      ? around('settings.page.account.signedInAdmin', 'handle', { handle: '' })
      : around('settings.page.account.signedIn', 'handle', { handle: '' }),
  );
</script>

<PageFrame title={t('settings.index.page.account')}>
  <section data-setting="account.logout">
    <p>{signedIn[0]}<b>{app.me?.handle}</b>{signedIn[1]}</p>
    <div class="row"><button onclick={() => app.logout()}>{t('settings.page.account.logOut')}</button></div>
    <p class="muted">{t('settings.page.account.about')}</p>
  </section>
  <DevicesSection />
</PageFrame>
