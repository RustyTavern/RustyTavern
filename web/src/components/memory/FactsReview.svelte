<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What the model proposes to add, change or remove about a character
     (MEM-08). Each is accepted or dismissed alone; after the last one the
     draft is gone. -->
<script lang="ts">
  import { errText } from '../../lib/app.svelte';
  import type { FactProposal, FactsDraft, MemoryDraft } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { changes } from '../../lib/memory/diff';
  import { covered, lineOf, type Messages } from '../../lib/memory/memory';

  interface Props {
    chat: ChatState;
    draft: MemoryDraft;
    facts: FactsDraft;
    messages: Messages | null;
  }
  let { chat, draft, facts, messages }: Props = $props();

  let busy = $state(false);
  let error = $state('');
  let list: HTMLElement | undefined = $state();

  const id = $derived(draft.generation.id);
  const short = $derived(draft.cut || draft.generation.status !== 'done');
  const left = $derived(facts.proposals.some((p) => p.state === 'open'));

  /** What it says, or what it would remove. */
  const said = (p: FactProposal) => lineOf({ title: p.title, content: p.content || (p.item?.content ?? '') });
  const what = (p: FactProposal) =>
    p.action === 'change' ? t('memory.facts.change') : p.action === 'remove' ? t('memory.facts.remove') : p.kind === 'fact' ? t('memory.facts.addFact') : t('memory.facts.addRelationship');

  function number(p: FactProposal): number | null {
    if (p.message_id === null) return null;
    const at = covered({ chat_id: chat.id, ranges: [{ first: p.message_id, last: p.message_id }] }, chat.id, messages);
    return at?.kind === 'here' ? at.from : null;
  }

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    error = '';
    try {
      await fn();
    } catch (e) {
      error = errText(e);
    }
    busy = false;
  }

  const settle = (p: FactProposal, how: 'accept' | 'dismiss') =>
    run(async () => {
      await chat.memories.settle(id, p.index, how);
      // The buttons just used are gone.
      list?.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
    });
</script>

{#if facts.proposals.length}
  {#if short}<p class="error">{t('memory.facts.short')}</p>{/if}
  <ul bind:this={list}>
    {#each facts.proposals as p (p.index)}
      <li class={{ settled: p.state !== 'open' }}>
        <div class="about">
          <span class="chip">{what(p)}</span>
          {#if number(p) !== null}<span class="muted">{t('memory.range.one', { from: number(p)! })}</span>{/if}
        </div>
        <p>
          {#if p.title}<b>{p.title}:</b>{' '}{/if}
          {#if p.action === 'change' && p.item}
            {#each changes(p.item.content, p.content) as c}{#if c.kind === 'added'}<ins>{c.text}</ins>{:else if c.kind === 'removed'}<del>{c.text}</del>{:else}{c.text}{/if}{/each}
          {:else if p.action === 'remove'}<del>{p.item?.content}</del>
          {:else}{p.content}{/if}
        </p>
        {#if p.state === 'open'}
          {#if p.changed}<p class="error">{t('memory.facts.changed')}</p>{/if}
          <div class="row">
            <button class="primary" disabled={busy || p.changed} aria-label={t('memory.facts.acceptNamed', { text: said(p) })} onclick={() => void settle(p, 'accept')}>{t('memory.facts.accept')}</button>
            <button disabled={busy} aria-label={t('memory.facts.dismissNamed', { text: said(p) })} onclick={() => void settle(p, 'dismiss')}>{t('memory.facts.dismiss')}</button>
          </div>
        {:else}<span class="muted">{p.state === 'accepted' ? t('memory.facts.accepted') : t('memory.facts.dismissed')}</span>{/if}
      </li>
    {/each}
  </ul>
{:else if facts.readable}
  <p>{t('memory.facts.nothing', { name: facts.character })}</p>
{:else}
  <p class="error">{t('memory.facts.unreadable')}</p>
  <div class="answer">{draft.generation.output}</div>
{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<div class="row">
  <button disabled={busy} title={t('memory.facts.againHint')} onclick={() => void run(() => chat.memories.rewrite(id))}>{t('memory.facts.again')}</button>
  <button disabled={busy} onclick={() => void run(() => chat.memories.discard(id))}>{left ? t('memory.facts.discard') : t('common.action.dismiss')}</button>
</div>

<style>
  p { margin: 0; overflow-wrap: anywhere; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  li { background: var(--bg-2); border-radius: var(--radius-sm); padding: 8px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  li.settled p { opacity: 0.6; }
  .about { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; font-size: var(--text-sm); }
  .chip { font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .row { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .answer { white-space: pre-wrap; overflow-wrap: anywhere; background: var(--bg-2); border-radius: var(--radius-sm); padding: 8px; max-height: 30vh; overflow: auto; }
  .error { color: var(--danger); }
  ins { color: var(--ok); }
  del { color: var(--danger); }
</style>
