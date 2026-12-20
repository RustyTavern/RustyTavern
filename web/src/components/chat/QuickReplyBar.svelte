<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The quick-reply buttons above the message box (UI-07). One row that
     scrolls sideways, so a phone keeps its room for the chat. -->
<script lang="ts">
  import type { Button } from '../../lib/chat/quickReplies';

  interface Props {
    buttons: Button[];
    busy?: boolean;
    onrun: (b: Button) => void;
    onedit: () => void;
  }
  let { buttons, busy = false, onrun, onedit }: Props = $props();
</script>

<div class="bar" role="toolbar" aria-label="Quick replies">
  {#each buttons as b (b.scope + b.key)}
    <!-- A button that cannot run stays pressable: pressing it says why. -->
    <button
      class={{ chip: true, off: !b.state.runnable }}
      disabled={busy}
      title={b.state.runnable ? (b.reply.title ?? b.reply.text) : `Not runnable. ${b.state.reason}`}
      onclick={() => onrun(b)}
    >{#if !b.state.runnable}<span class="mark" aria-hidden="true">⊘</span>{/if}{b.reply.label}{#if !b.state.runnable}<span class="sr"> (not runnable)</span>{/if}</button>
  {/each}
  <button class="icon edit" aria-label="Edit quick replies" onclick={onedit}>Edit</button>
</div>

<style>
  .bar { display: flex; gap: 6px; align-items: center; padding: 6px 8px 0; overflow-x: auto; border-top: 1px solid var(--border); background: var(--bg-2); scrollbar-width: thin; }
  .chip { flex: none; border-radius: 16px; padding: 4px 12px; min-height: 36px; font-size: 13px; max-width: 60vw; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chip.off { border-style: dashed; color: var(--muted); }
  .mark { font-size: 11px; margin-right: 4px; }
  .edit { flex: none; font-size: 12px; min-height: 36px; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
</style>
