<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page links under the chat list, as icons. -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import IconButton from './ui/IconButton.svelte';

  export type NavPage = 'library' | 'tags' | 'settings' | 'trash' | 'queue';

  interface Props {
    queued: number;
    unsent: number;
    onunsent: () => void;
    onpage: (page: NavPage) => void;
    onsearch: () => void;
  }
  let { queued, unsent, onunsent, onpage, onsearch }: Props = $props();
</script>

<nav class="side-foot" aria-label={t('shell.nav.label')}>
  <IconButton icon="characters" label={t('shell.nav.characters')} onclick={() => onpage('library')} />
  <IconButton icon="tags" label={t('shell.nav.tags')} onclick={() => onpage('tags')} />
  <IconButton icon="search" label={t('shell.nav.search')} hint={t('shell.nav.searchHint')} onclick={onsearch} />
  <IconButton icon="settings" label={t('shell.nav.settings')} onclick={() => onpage('settings')} />
  <IconButton icon="trash" label={t('shell.nav.trash')} onclick={() => onpage('trash')} />
  {#if queued}
    <IconButton icon="queue" label={t('shell.nav.queue', { count: queued })} hint={t('shell.nav.queueHint')} onclick={() => onpage('queue')}>{queued}</IconButton>
  {/if}
  {#if unsent > 0}<button class="pending" title={t('shell.nav.unsentHint')} onclick={onunsent}>{t('shell.nav.unsent', { count: unsent })}</button>{/if}
</nav>

<style>
  .side-foot { display: flex; gap: 2px; align-items: center; padding: 4px 6px; border-top: 1px solid var(--border); }
  .pending { margin-left: auto; font-size: var(--text-sm); color: var(--quote); }
</style>
