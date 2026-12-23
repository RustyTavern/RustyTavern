<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A message the server does not have yet (SYS-07). While it waits, or after
     the server refused it, it can be edited, sent again or removed. -->
<script lang="ts">
  import { onDestroy, tick, type Snippet } from 'svelte';
  import { app } from '../../lib/app.svelte';
  import type { PendingMessage } from '../../lib/chat/chat.svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import { t } from '../../lib/i18n/index.svelte';
  import { outbox } from '../../lib/sync/outbox';

  let { m, children }: { m: PendingMessage; children?: Snippet } = $props();

  const refused = $derived(m.refused !== undefined);
  const waiting = $derived(refused || m.waiting || app.conn !== 'open');
  const key = $derived(`unsent:${m.op_id}`);
  let editing = $state(false);
  let draft = $state('');
  let box = $state<HTMLTextAreaElement>();
  const empty = $derived(!draft.trim() && !m.images?.length);

  function gone() {
    app.toast(t('chat.unsent.alreadySent'));
  }

  async function edit() {
    // It must not go out while its text is being changed.
    if (!(await outbox.hold(m.op_id))) return gone();
    draft = (await loadDraft(key)) || m.text;
    editing = true;
    await tick();
    box?.focus();
  }

  function cancel() {
    editing = false;
    clearDraft(key);
    outbox.release(m.op_id);
  }

  async function save() {
    if (empty) return;
    if (!(await outbox.revise(m.op_id, draft.trim()))) return gone();
    editing = false;
    clearDraft(key);
  }

  async function remove() {
    const id = m.op_id;
    clearDraft(key);
    if (!(await outbox.discard(id))) gone();
  }

  // Leaving the page mid-edit lets the message go as it was; the edit stays a draft.
  onDestroy(() => {
    if (editing) outbox.release(m.op_id);
  });
</script>

<div class="unsent" data-op={m.op_id}>
  {#if editing}
    <textarea
      bind:this={box}
      bind:value={draft}
      rows="3"
      aria-label={t('chat.unsent.editLabel')}
      oninput={() => saveDraft(key, draft)}
      onkeydown={(e) => {
        if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
          e.preventDefault();
          void save();
        }
      }}
    ></textarea>
    <div class="actions">
      <button onclick={cancel}>{t('common.action.cancel')}</button>
      <button class="primary" disabled={empty} onclick={save}>{refused ? t('chat.unsent.saveAndSend') : t('common.action.save')}</button>
    </div>
  {:else}
    {#if children}{@render children()}{:else}<p class="text">{m.text || t('chat.unsent.image')}</p>{/if}
    <div class="status">
      {#if refused}
        <span class="error">{t('chat.unsent.refused', { reason: m.refused ?? '' })}</span>
        <button onclick={() => outbox.retry(m.op_id)}>{t('common.action.retry')}</button>
      {:else}
        <span class="muted" title={waiting ? t('chat.unsent.waitingHint') : undefined}>{waiting ? t('chat.unsent.waiting') : t('chat.view.sending')}</span>
      {/if}
      {#if waiting}
        <button onclick={edit}>{t('common.action.edit')}</button>
        <button onclick={remove}>{t('chat.unsent.remove')}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .text { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  .status, .actions { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-top: 4px; font-size: var(--text-sm); }
  .actions { justify-content: flex-end; }
  .status button { font-size: var(--text-sm); padding: 4px 10px; min-height: 32px; }
  textarea { width: 100%; box-sizing: border-box; resize: vertical; }
</style>
