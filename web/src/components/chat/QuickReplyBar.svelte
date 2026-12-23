<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The quick-reply buttons above the message box (UI-07). One row that
     scrolls sideways, so a phone keeps its room for the chat. -->
<script lang="ts">
  import type { Button } from '../../lib/chat/quickReplies';
  import { t } from '../../lib/i18n/index.svelte';

  interface Props {
    buttons: Button[];
    busy?: boolean;
    onrun: (b: Button) => void;
    onedit: () => void;
  }
  let { buttons, busy = false, onrun, onedit }: Props = $props();
</script>

<div class="bar" role="toolbar" aria-label={t('chat.quickReplies.row')}>
  {#each buttons as b (b.scope + b.key)}
    <button class="chip" disabled={busy} title={b.reply.title ?? b.reply.text} onclick={() => onrun(b)}>{b.reply.label}</button>
  {/each}
  <button class="icon edit" aria-label={t('chat.quickReplies.edit')} onclick={onedit}>{t('common.action.edit')}</button>
</div>

<style>
  .bar { display: flex; gap: 6px; align-items: center; padding: 6px 8px 0; overflow-x: auto; border-top: 1px solid var(--border); background: var(--bg-2); scrollbar-width: thin; }
  .chip { flex: none; border-radius: var(--radius-lg); padding: 4px 12px; min-height: 36px; font-size: var(--text-md); max-width: 60vw; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .edit { flex: none; font-size: var(--text-sm); min-height: 36px; }
</style>
