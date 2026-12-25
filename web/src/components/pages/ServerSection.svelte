<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Which server the desktop window shows. Only inside that window, which
     answers the link itself (rt-desktop's nav.rs). -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import { CHOOSE_SERVER, showsRemote } from '../../lib/settings/window';
</script>

<section data-setting="server.change">
  <h2>{t('settings.server.title')}</h2>
  <p class="muted">{showsRemote ? t('settings.server.remote', { host: location.host }) : t('settings.server.local')}</p>
  <p><a href={CHOOSE_SERVER}>{t('settings.server.change')}</a></p>
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  p { margin: 0; }
</style>
