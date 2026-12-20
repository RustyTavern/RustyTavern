<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page links under the chat list, as icons. -->
<script lang="ts">
  import { S } from '../lib/ui/strings';
  import IconButton from './ui/IconButton.svelte';

  export type NavPage = 'library' | 'settings' | 'trash' | 'queue';

  interface Props {
    queued: number;
    unsent: number;
    onpage: (page: NavPage) => void;
    onsearch: () => void;
  }
  let { queued, unsent, onpage, onsearch }: Props = $props();
</script>

<nav class="side-foot" aria-label={S.nav.label}>
  <IconButton icon="characters" label={S.nav.characters} onclick={() => onpage('library')} />
  <IconButton icon="search" label={S.nav.search} hint={S.nav.searchHint} onclick={onsearch} />
  <IconButton icon="settings" label={S.nav.settings} onclick={() => onpage('settings')} />
  <IconButton icon="trash" label={S.nav.trash} onclick={() => onpage('trash')} />
  {#if queued}
    <IconButton icon="queue" label={S.nav.queue(queued)} hint={S.nav.queueHint} onclick={() => onpage('queue')}>{queued}</IconButton>
  {/if}
  {#if unsent > 0}<span class="pending" title={S.nav.unsentHint}>{S.nav.unsent(unsent)}</span>{/if}
</nav>

<style>
  .side-foot { display: flex; gap: 2px; align-items: center; padding: 4px 6px; border-top: 1px solid var(--border); }
  .pending { margin-left: auto; font-size: 12px; color: var(--quote); }
</style>
