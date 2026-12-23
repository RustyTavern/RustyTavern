<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What the model did while it wrote this reply, and the question when a
     call needs the user's answer (EXT-03). -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import type { ToolCallPart, ToolCallState } from '../../lib/api/types';
  import type { RowContext } from '../../lib/chat/row';
  import { answerCall, argumentsText, callsOf, toolName } from '../../lib/chat/toolCalls';
  import QuestionCard from './QuestionCard.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  /** `waiting` draws only the calls that wait for the user; without it, the rest. */
  let { row, waiting = false }: { row: RowContext; waiting?: boolean } = $props();
  const calls = $derived(callsOf(row.m).filter((c) => (c.call.state === 'asking') === waiting));
  let answering = $state<number | null>(null);

  const STATE: Record<ToolCallState, () => string> = {
    asking: () => t('chat.tools.state.asking'),
    allowed: () => t('chat.tools.state.allowed'),
    refused: () => t('chat.tools.state.refused'),
    running: () => t('chat.tools.state.running'),
    done: () => t('chat.tools.state.done'),
    failed: () => t('chat.tools.state.failed'),
    may_have_run: () => t('chat.tools.state.mayHaveRun'),
  };

  async function answer(call: ToolCallPart, allow: boolean, always = false) {
    if (answering !== null) return;
    answering = call.step;
    // Saved first, so the next call of this reply does not ask again.
    if (!always || (await app.setUserSetting(`tool.${call.tool}`, 'always'))) await answerCall(call.step, allow);
    answering = null;
  }

  async function reply(call: ToolCallPart, text: string | null): Promise<boolean> {
    if (answering !== null) return false;
    answering = call.step;
    const sent = await answerCall(call.step, text !== null, text ?? undefined);
    answering = null;
    return sent;
  }
</script>

{#if calls.length}
  <ul class="calls" aria-label={t('chat.tools.label')}>
    {#each calls as { call, result } (call.step)}
      {const name = $derived(toolName(call.tool, call.label))}
      {const sent = $derived(argumentsText(call.arguments))}
      <li>
        {#if call.question}
          <QuestionCard
            step={call.step}
            question={call.question}
            open={call.state === 'asking'}
            answer={call.state === 'done' ? result : null}
            busy={answering !== null}
            onanswer={(text) => reply(call, text)}
          />
        {:else if call.state === 'asking'}
          <p>{t('chat.tools.asks', { name })}</p>
          {#if sent}<pre>{sent}</pre>{/if}
          <div class="answer">
            <button class="primary" disabled={answering !== null} onclick={() => answer(call, true)}>{t('chat.tools.allow')}</button>
            <button disabled={answering !== null} onclick={() => answer(call, false)}>{t('chat.tools.refuse')}</button>
            <button disabled={answering !== null} title={t('chat.tools.alwaysHint', { name })} onclick={() => answer(call, true, true)}>{t('chat.tools.always')}</button>
          </div>
        {:else}
          <details>
            <summary>{name} <span class={['muted', { warn: call.state === 'may_have_run' || call.state === 'failed' }]}>{STATE[call.state]?.() ?? call.state}</span></summary>
            {#if sent}<span class="muted">{t('chat.tools.input')}</span><pre>{sent}</pre>{/if}
            {#if result !== null}<span class="muted">{t('chat.tools.result')}</span><pre>{result}</pre>{/if}
          </details>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<style>
  .calls { list-style: none; margin: 0 0 8px; padding: 0 0 0 10px; border-left: 2px solid var(--border); display: grid; gap: 6px; font-size: 0.92em; }
  p { margin: 0 0 4px; }
  summary { cursor: pointer; user-select: none; }
  pre { margin: 2px 0 6px; white-space: pre-wrap; overflow-wrap: anywhere; font-size: var(--text-sm); max-height: 240px; overflow-y: auto; }
  .answer { display: flex; gap: 6px; flex-wrap: wrap; }
  .warn { color: var(--danger); }
</style>
