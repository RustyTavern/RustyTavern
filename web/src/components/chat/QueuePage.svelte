<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every job being written or waiting, across chats (GEN-02). Order is
     the server's: running first, then starting, then priority, then
     position. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { Generation } from '../../lib/api/types';
  import { progressText, queue } from '../../lib/chat/generation.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  onMount(() => {
    void queue.load().catch(() => undefined);
  });

  const KIND: Record<string, () => string> = {
    new: () => t('chat.queue.kind.new'),
    swipe: () => t('chat.queue.kind.swipe'),
    continue: () => t('chat.queue.kind.continue'),
    impersonate: () => t('chat.queue.kind.impersonate'),
    summary: () => t('chat.queue.kind.summary'),
    text: () => t('chat.queue.kind.text'),
  };

  const waiting = $derived(queue.items.filter((g) => g.status === 'queued' && !g.starting));

  async function act(fn: () => Promise<void>) {
    try {
      await fn();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function openChat(g: Generation) {
    if (g.chat_id !== null) app.open({ kind: 'chat', id: g.chat_id });
  }

  function up(g: Generation) {
    const i = waiting.indexOf(g);
    const before = waiting[i - 1];
    if (before) void act(() => queue.move(g, before.id));
  }

  function down(g: Generation) {
    const i = waiting.indexOf(g);
    const after = waiting[i + 2];
    // Before the one two places down; at the end, after the last.
    if (after) void act(() => queue.move(g, after.id));
    else if (waiting[i + 1]) void act(async () => queue.move(waiting[i + 1]!, g.id));
  }
</script>

<div class="queue">
  {#if queue.items.length === 0}
    <p class="muted">{t('chat.queue.empty')}</p>
  {:else}
    <ol>
      {#each queue.items as g (g.id)}
        <li class={{ running: g.status !== 'queued' }}>
          {#if g.character_id !== null}
            <button class="link" onclick={() => app.open({ kind: 'character', id: g.character_id! })}>{g.label}</button>
          {:else if g.label}<span>{g.label}</span>{/if}
          {#if g.chat_id !== null}
            <button class="link" onclick={() => openChat(g)}>{app.chatTitle(g.chat_id)}</button>
          {/if}
          <span class="muted small">{g.character_id !== null ? t('chat.queue.kind.cardReview') : (KIND[g.kind]?.() ?? g.kind)}{g.status === 'queued' ? '' : ` · ${g.status === 'running' ? t('chat.queue.writing') : t('chat.queue.needsAnswer')}`}</span>
          {#if g.progress}
            {const at = $derived(progressText(g.progress))}
            <span class="muted small">{at.place} {at.time ?? ''}</span>
          {/if}
          <span class="grow"></span>
          {#if g.status === 'queued' && !g.starting}
            <button class="icon" disabled={waiting.indexOf(g) === 0} onclick={() => act(() => queue.move(g))} title={t('chat.queue.nextHint')}>{t('chat.queue.next')}</button>
            <button class="icon" disabled={waiting.indexOf(g) === 0} onclick={() => up(g)} aria-label={t('chat.queue.up')}>↑</button>
            <button class="icon" disabled={waiting.indexOf(g) === waiting.length - 1} onclick={() => down(g)} aria-label={t('chat.queue.down')}>↓</button>
          {/if}
          <button class="icon danger" onclick={() => act(() => queue.cancel(g))}>{g.status === 'queued' ? t('chat.queue.remove') : t('chat.queue.stop')}</button>
        </li>
      {/each}
    </ol>
    <p class="muted small">{t('chat.queue.note')}</p>
  {/if}
</div>

<style>
  .queue { padding: 12px; max-width: 640px; margin: 0 auto; display: grid; gap: 8px; }
  ol { margin: 0; padding-left: 20px; display: grid; gap: 4px; }
  li { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  li.running { font-weight: 600; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  .link { background: none; border: none; color: var(--accent); cursor: pointer; padding: 0; font: inherit; }
  .danger { color: var(--danger); }
</style>
