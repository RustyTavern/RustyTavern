<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The summary settings for all chats (#875). -->
<script lang="ts">
  import SummarySettings from '../memory/SummarySettings.svelte';
  import { t } from '../../lib/i18n/index.svelte';
</script>

<div class="summaries">
  <h1>{t('settings.index.page.longChats')}</h1>
  <p class="muted">{t('summary.page.about')}</p>
  <SummarySettings />
</div>

<style>
  .summaries { padding: 16px; max-width: 760px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
</style>
