<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The row of things to do with one message. Icons only: each button's
     name is its tooltip and its label for screen readers. -->
<script lang="ts">
  import { S } from '../../lib/ui/strings';
  import IconButton from '../ui/IconButton.svelte';

  interface Props {
    /** Only replies from a character have lore to show. */
    hasLore: boolean;
    loreShown: boolean;
    isLast: boolean;
    onedit: () => void;
    oncopy: () => void;
    onlore: () => void;
    onbranch: () => void;
    oncopychat: () => void;
    ondelete: () => void;
  }
  let { hasLore, loreShown, isLast, onedit, oncopy, onlore, onbranch, oncopychat, ondelete }: Props = $props();
</script>

<div class="actions" role="toolbar" aria-label={S.message.actions}>
  <IconButton icon="edit" label={S.message.edit} onclick={onedit} />
  <IconButton icon="copy" label={S.message.copyText} onclick={oncopy} />
  {#if hasLore}<IconButton icon="lore" label={loreShown ? S.message.loreHide : S.message.loreShow} pressed={loreShown} onclick={onlore} />{/if}
  <!-- The newest message is already where the next one goes, so there is nothing to branch from. -->
  {#if !isLast}<IconButton icon="branch" label={S.message.branch} onclick={onbranch} />{/if}
  <IconButton icon="copyChat" label={S.message.copyChat} onclick={oncopychat} />
  <IconButton icon="trash" label={isLast ? S.message.del : S.message.delFrom} danger onclick={ondelete} />
</div>

<style>
  .actions { display: flex; gap: 2px; margin: 2px 0 6px; flex-wrap: wrap; }
</style>
