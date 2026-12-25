<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copy characters and chats to another server, or bring some in (OPS-14). -->
<script lang="ts">
  import CopyReceive from './CopyReceive.svelte';
  import CopySend from './CopySend.svelte';
  import { t } from '../../lib/i18n/index.svelte';
</script>

<div class="copy">
  <h1>{t('settings.index.page.copy')}</h1>
  <p class="muted">{t('copy.intro')}</p>
  <CopySend />
  <CopyReceive />
</div>

<style>
  .copy { padding: 16px; max-width: 640px; display: grid; gap: 14px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
</style>
