<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Steps through the messages that share this one's place. -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import type { RowContext } from '../../lib/chat/row';

  let { row }: { row: RowContext } = $props();
  const m = $derived(row.m);
</script>

<span class="nav" title={t('chat.branches.title')}>
  <button class="icon" aria-label={t('chat.message.branchPrevious')} disabled={m.sibling_index === 0} onclick={() => row.chat.switchBranch(m, -1)}>⟨</button>
  {t('chat.message.branchPosition', { index: m.sibling_index + 1, total: m.siblings })}
  <button class="icon" aria-label={t('chat.message.branchNext')} disabled={m.sibling_index + 1 >= m.siblings} onclick={() => row.chat.switchBranch(m, 1)}>⟩</button>
</span>

<style>
  .nav { font-size: var(--text-sm); color: var(--muted); display: inline-flex; align-items: center; }
</style>
