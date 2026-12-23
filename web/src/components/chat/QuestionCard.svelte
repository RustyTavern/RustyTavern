<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A question the model asks while it writes a reply (EXT-05): its choices,
     a box for any other answer, and the answer once there is one. -->
<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import type { ToolQuestion } from '../../lib/api/types';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import { t } from '../../lib/i18n/index.svelte';

  interface Props {
    step: number;
    question: ToolQuestion;
    /** The question still waits. */
    open: boolean;
    /** The user's words; null when there are none. */
    answer: string | null;
    busy: boolean;
    /** Sends an answer, or null to skip. False when it did not arrive. */
    onanswer: (text: string | null) => Promise<boolean>;
  }
  let { step, question, open, answer, busy, onanswer }: Props = $props();

  const coarse = window.matchMedia('(pointer: coarse)').matches;
  const draft = untrack(() => `answer:${step}`);
  let text = $state('');

  onMount(async () => {
    if (!open) return;
    const kept = await loadDraft(draft);
    if (kept && !text) text = kept;
  });

  async function send(value: string | null) {
    if (busy || value?.trim() === '') return;
    // What was typed stays until the server has the answer.
    if (await onanswer(value)) clearDraft(draft);
  }

  function key(e: KeyboardEvent) {
    // Phones use the button; Enter adds a line there, as in the message box.
    if (e.key !== 'Enter' || e.shiftKey || coarse || e.isComposing) return;
    e.preventDefault();
    void send(text);
  }
</script>

<div class="question" role="group" aria-label={t('chat.question.label')}>
  <p class="asked">{question.text}</p>
  {#if open}
    {#if question.choices.length}
      <div class="choices">
        {#each question.choices as c (c)}
          <button disabled={busy} onclick={() => send(c)}>{c}</button>
        {/each}
      </div>
    {/if}
    <textarea
      rows="2"
      bind:value={text}
      aria-label={t('chat.question.answer')}
      placeholder={question.choices.length ? t('chat.question.ownAnswer') : t('chat.question.answer')}
      oninput={() => saveDraft(draft, text)}
      onkeydown={key}
    ></textarea>
    <div class="choices">
      <button class="primary" disabled={busy || !text.trim()} onclick={() => send(text)}>{t('chat.question.send')}</button>
      <button disabled={busy} title={t('chat.question.skipHint')} onclick={() => send(null)}>{t('chat.question.skip')}</button>
    </div>
  {:else if answer !== null}
    <p><span class="muted">{t('chat.question.answered')}</span> {answer}</p>
  {:else}
    <p class="muted">{t('chat.question.unanswered')}</p>
  {/if}
</div>

<style>
  .question { display: grid; gap: 6px; }
  p { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  .asked { font-weight: 600; }
  .choices { display: flex; gap: 6px; flex-wrap: wrap; }
  .choices button { max-width: 100%; white-space: normal; overflow-wrap: anywhere; text-align: start; }
  textarea { width: 100%; resize: vertical; }
</style>
