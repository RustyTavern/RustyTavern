<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One extension's view under one message. This component exists while the
     row does, so its life is the slot's. -->
<script lang="ts">
  import { untrack } from 'svelte';
  import type { Message } from '../../lib/api/types';
  import { type ChatState, textOf } from '../../lib/chat/chat.svelte';
  import { press } from '../../lib/ext/press';
  import type { Renderer } from '../../lib/ext/registry.svelte';
  import { type Slot, rows } from '../../lib/ext/rows.svelte';
  import PanelNodes from './PanelNodes.svelte';

  let { renderer, m, chat, inReach }: { renderer: Renderer; m: Message; chat: ChatState; inReach: boolean } = $props();

  let slot = $state.raw<Slot | null>(null);
  $effect(() => {
    if (!inReach) return;
    const mine = untrack(() => rows.open(renderer.extension, renderer.id, m));
    slot = mine;
    return () => rows.close(mine);
  });

  /** Everything the extension is told about the message. */
  const told = $derived(JSON.stringify([m.rev, m.author_kind, m.author_name, m.hidden, m.status, textOf(m), chat.shownText(m)]));
  $effect(() => {
    void told;
    if (slot) rows.update(slot, untrack(() => m));
  });
  const view = $derived(slot?.view);
</script>

{#if slot && view?.nodes.length}
  <!-- Always named, so it cannot pass for part of the message. -->
  <div class="view" role="group" aria-label={renderer.by} data-testid="message-view" inert={!slot.live || !inReach}>
    <span class="by muted">{renderer.by}</span>
    <PanelNodes nodes={view.nodes} onpress={(node, value) => slot && void press(renderer, `message:${slot.id}`, { view: view.view, node, value })} />
  </div>
{/if}

<style>
  .view { display: grid; gap: 6px; margin-top: 8px; padding: 6px 10px; border-left: 2px solid var(--border); font-family: var(--font); font-size: var(--text-md); font-style: normal; min-width: 0; }
  .by { font-size: var(--text-xs); }
</style>
