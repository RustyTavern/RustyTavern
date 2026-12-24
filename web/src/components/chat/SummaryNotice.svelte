<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Says in the chat that a summary draft waits for review or an update
     failed (#814): no other automatic update runs until a draft is dealt
     with, and only the panel showed it. -->
<script lang="ts">
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { chat }: { chat: ChatState } = $props();

  let dismissed = $state(0);
  const sum = $derived(chat.summary);
  const job = $derived(sum.job && sum.job.id !== dismissed && !sum.open ? sum.job : null);
  const text = $derived.by(() => {
    if (!job || job.status === 'queued' || job.status === 'running') return null;
    if (job.draft === 'open') return t('summary.notice.draft');
    return job.status === 'error' ? t('summary.notice.failed') : null;
  });
</script>

{#if job && text}
  <div class="notice" role="status" data-testid="summary-notice">
    <span>{text}</span>
    <button onclick={() => void sum.show()}>{t('summary.notice.open')}</button>
    <button class="icon" aria-label={t('common.action.dismiss')} onclick={() => (dismissed = job.id)}>✕</button>
  </div>
{/if}

<style>
  .notice { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 8px 14px; font-size: var(--text-md); }
</style>
