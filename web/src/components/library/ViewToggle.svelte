<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Switches this device between the grid and the gallery (LIB-16). -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import { libraryView } from '../../lib/library/view.svelte';
  import IconButton from '../ui/IconButton.svelte';

  const grid = $derived(libraryView.current === 'grid');
</script>

<IconButton icon={grid ? 'gallery' : 'grid'} label={grid ? t('collections.view.gallery') : t('collections.view.grid')} onclick={() => libraryView.toggle()} />
