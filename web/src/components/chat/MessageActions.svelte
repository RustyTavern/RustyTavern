<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The row of things to do with one message. Icons only: each button's
     name is its tooltip and its label for screen readers. -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import IconButton from '../ui/IconButton.svelte';

  interface Props {
    /** Only replies from a character have lore to show. */
    hasLore: boolean;
    loreShown: boolean;
    isLast: boolean;
    onedit: () => void;
    oncopy: () => void;
    onlore: () => void;
    hidden: boolean;
    onhide: () => void;
    onbranch: () => void;
    oncopychat: () => void;
    ondelete: () => void;
    /** Starts picking several messages, with this one picked. */
    onselect: () => void;
    /** Writes the chat summary up to this message. */
    onsummarize: () => void;
  }
  let { hasLore, loreShown, isLast, hidden, onhide, onedit, oncopy, onlore, onbranch, oncopychat, ondelete, onselect, onsummarize }: Props = $props();
</script>

<div class="actions" role="toolbar" aria-label={t('chat.message.actions')}>
  <IconButton icon="edit" label={t('chat.message.edit')} onclick={onedit} />
  <IconButton icon="copy" label={t('chat.message.copyText')} onclick={oncopy} />
  {#if hasLore}<IconButton icon="lore" label={loreShown ? t('chat.message.loreHide') : t('chat.message.loreShow')} pressed={loreShown} onclick={onlore} />{/if}
  <IconButton icon={hidden ? 'show' : 'hide'} label={hidden ? t('chat.message.unhide') : t('chat.message.hide')} onclick={onhide} />
  <!-- The newest message is already where the next one goes, so there is nothing to branch from. -->
  {#if !isLast}<IconButton icon="branch" label={t('chat.message.branch')} onclick={onbranch} />{/if}
  <IconButton icon="copyChat" label={t('chat.message.copyChat')} onclick={oncopychat} />
  <IconButton icon="select" label={t('chat.select.start')} onclick={onselect} />
  <IconButton icon="summary" label={t('summary.upToHere')} onclick={onsummarize} />
  <IconButton icon="trash" label={isLast ? t('chat.message.del') : t('chat.message.delFrom')} danger onclick={ondelete} />
</div>

<style>
  .actions { display: flex; justify-content: flex-end; gap: 2px; margin: 2px 0 6px; flex-wrap: wrap; }
</style>
