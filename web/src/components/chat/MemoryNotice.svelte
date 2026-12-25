<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Says in the chat that memories the model wrote wait for review, or that
     one could not be written (MEM-02). Like the summary's notice it waits for
     the toast about the same draft to go, which would cover it (#820). -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { chat }: { chat: ChatState } = $props();

  const mem = $derived(chat.memories);
  const shown = $derived(mem.newest > mem.dismissed && !mem.open && !app.memoryReady.covers(chat.id) ? mem.attention : null);
</script>

{#if shown}
  <div class="notice" role="status" data-testid="memory-notice">
    <span>{shown === 'draft' ? t('memory.notice.draft', { count: mem.waiting }) : t('memory.notice.failed')}</span>
    <button onclick={() => void mem.show()}>{t('memory.notice.open')}</button>
    <button class="icon" aria-label={t('common.action.dismiss')} onclick={() => (mem.dismissed = mem.newest)}>✕</button>
  </div>
{/if}

<style>
  .notice { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 8px 14px; font-size: var(--text-md); }
</style>
