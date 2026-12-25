<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What an administrator looks after, and in the desktop window which server
     it shows. -->
<script lang="ts">
  import AdminSections from '../pages/AdminSections.svelte';
  import ServerSection from '../pages/ServerSection.svelte';
  import PageFrame from './PageFrame.svelte';
  import { app } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { showsRemote, windowEngine } from '../../lib/settings/window';

  let { active = true }: { active?: boolean } = $props();
</script>

<PageFrame title={t('settings.index.page.server')}>
  {#if windowEngine || showsRemote}<ServerSection />{/if}
  {#if app.me?.admin}<AdminSections {active} />{/if}
</PageFrame>
