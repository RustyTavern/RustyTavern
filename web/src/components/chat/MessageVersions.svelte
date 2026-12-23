<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Earlier versions of the swipe on screen, newest first. Restoring one is
     an edit, so the text it replaces shows up here as a version too. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, qs } from '../../lib/api/http';
  import type { Message, MessageVersion, MessageVersions } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  let { m, chat }: { m: Message; chat: ChatState } = $props();

  let list = $state<MessageVersions | null>(null);
  let error = $state('');
  let busy = $state(false);

  // Another swipe, or a new edit from any tab, reloads the list.
  $effect(() => {
    const [id, swipe] = [m.id, m.active_swipe];
    void m.rev;
    let stale = false;
    http
      .get<MessageVersions>(`/api/messages/${id}/versions` + qs({ swipe }))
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

  const when = (secs: number) => fmt.dateTime(secs * 1000);

  async function restore(v: MessageVersion) {
    busy = true;
    try {
      if (await chat.restoreVersion(m, v)) app.toast(t('chat.versions.restored'));
    } finally {
      busy = false;
    }
  }
</script>

<div class="versions" role="region" aria-label={t('chat.versions.region')}>
  {#if error}
    <p class="error small">{error}</p>
  {:else if !list}
    <p class="muted small">{t('common.state.loading')}</p>
  {:else if list.versions.length === 0}
    <p class="muted small">{t('chat.versions.none')}</p>
  {:else}
    <ol>
      {#each list.versions as v (v.id)}
        <li>
          <div class="head">
            <span class="muted small">
              {v.kind === 'reasoning' ? t('chat.versions.reasoningReplaced', { when: when(v.replaced_at) }) : t('chat.versions.replaced', { when: when(v.replaced_at) })}
            </span>
            <button class="small" title={t('chat.versions.restoreHint')} disabled={busy} onclick={() => restore(v)}>{t('chat.versions.restore')}</button>
          </div>
          <p class="text">{v.content}</p>
        </li>
      {/each}
    </ol>
  {/if}
</div>

<style>
  .versions { margin: 4px 0 8px; padding: 6px 8px; border-radius: var(--radius-sm); background: var(--panel-2); font-style: normal; }
  ol { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; max-height: 40vh; overflow-y: auto; }
  li + li { border-top: 1px solid var(--border); padding-top: 6px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .text { margin: 2px 0 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
</style>
