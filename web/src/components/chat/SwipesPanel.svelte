<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every alternate reply of a message with a preview, to pick or remove
     one, and the removed ones to bring back. -->
<script lang="ts">
  import { errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { SwipeList } from '../../lib/api/types';
  import type { RowContext } from '../../lib/chat/row';
  import { keepSwipe, removeSwipe, restoreSwipes } from '../../lib/chat/swipes';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  let { row }: { row: RowContext } = $props();
  const m = $derived(row.m);

  let list = $state<SwipeList | null>(null);
  let error = $state('');
  let busy = $state(false);

  // Any change to the message, from any tab, reloads the list.
  $effect(() => {
    const id = m.id;
    void m.rev;
    let stale = false;
    http
      .get<SwipeList>(`/api/messages/${id}/swipes`)
      .then((l) => {
        if (stale) return;
        list = l;
        error = '';
      })
      .catch((e) => {
        if (!stale) error = errText(e);
      });
    return () => {
      stale = true;
    };
  });

  // The numbers in an older list may mean other replies by now.
  const ready = $derived(!busy && list?.rev === m.rev);

  async function run(what: () => Promise<void>) {
    busy = true;
    try {
      await what();
    } finally {
      busy = false;
    }
  }
</script>

<div class="overview" role="region" aria-label={t('terms.swipe.overview')}>
  {#if error}
    <p class="error small">{error}</p>
  {:else if !list}
    <p class="muted small">{t('common.state.loading')}</p>
  {:else}
    <ol>
      {#each list.swipes as s (s.index)}
        <li class={{ shown: s.index === list.active }} aria-label={t('terms.swipe.number', { index: s.index + 1 })}>
          <div class="head">
            <span class="muted small">{s.index + 1}{#if s.images}&nbsp;· {t('terms.swipe.images', { count: s.images })}{/if}</span>
            <span class="buttons">
              {#if s.index === list.active}
                <span class="muted small">{t('terms.swipe.shown')}</span>
              {:else}
                <button class="small" disabled={!ready} onclick={() => run(() => row.chat.selectSwipe(m, s.index))}>{t('terms.swipe.show')}</button>
              {/if}
              {#if list.swipes.length > 1}
                <button class="small" title={t('terms.swipe.keepOnlyHint')} disabled={!ready} onclick={() => run(() => keepSwipe(row.chat, m, s.index))}>{t('terms.swipe.keepOnly')}</button>
                <button class="small" disabled={!ready} onclick={() => run(() => removeSwipe(row.chat, m, s.index))}>{t('terms.swipe.remove')}</button>
              {/if}
            </span>
          </div>
          {#if s.preview}<p class="text">{s.preview}{s.truncated ? '…' : ''}</p>{:else}<p class="muted small">{t('terms.swipe.empty')}</p>{/if}
        </li>
      {/each}
    </ol>
    {#if m.author_kind === 'character'}
      <button class="small" disabled={!ready} onclick={() => row.newSwipe()}>{t('terms.swipe.new')}</button>
    {/if}
    {#if list.removed.length}
      <h4>{t('terms.swipe.removedTitle')}</h4>
      <ul>
        {#each list.removed as r (r.id)}
          <li>
            <div class="head">
              <span class="muted small">{t('terms.swipe.removedAt', { when: fmt.dateTime(r.removed_at * 1000) })}</span>
              <button class="small" disabled={!ready} onclick={() => run(() => restoreSwipes(row.chat, m, [r.id]))}>{t('terms.swipe.restore')}</button>
            </div>
            <p class="text muted">{r.preview || t('terms.swipe.empty')}</p>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
</div>

<style>
  .overview { margin: 4px 0 8px; padding: 6px 8px; border-radius: var(--radius-sm); background: var(--panel-2); font-style: normal; max-height: 60vh; overflow-y: auto; }
  ol, ul { list-style: none; margin: 0 0 6px; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  li { padding: 4px 6px; border-left: 3px solid transparent; }
  li.shown { border-left-color: var(--accent); }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 4px 8px; flex-wrap: wrap; }
  .buttons { display: inline-flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .text { white-space: pre-wrap; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 5; line-clamp: 5; overflow: hidden; }
  p { margin: 2px 0 0; }
  h4 { margin: 8px 0 4px; font-size: var(--text-sm); }
  .small { font-size: var(--text-sm); }
</style>
