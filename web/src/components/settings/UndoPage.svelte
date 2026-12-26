<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Safe mode, and going back to earlier settings. -->
<script lang="ts">
  import SnapshotsSection from '../pages/SnapshotsSection.svelte';
  import PageFrame from './PageFrame.svelte';
  import { t } from '../../lib/i18n/index.svelte';
</script>

<PageFrame title={t('settings.index.page.undo')}><SnapshotsSection /></PageFrame>
