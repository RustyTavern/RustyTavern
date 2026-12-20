<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { onMount } from 'svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import { queue } from '../../lib/chat/generation.svelte';
  import LiveTextarea from './LiveTextarea.svelte';

  interface Props {
    chatId: number;
    draftKey: string;
    onsend: (text: string) => void;
    ongenerate: (kind: 'new' | 'continue' | 'impersonate') => void;
    onstop: () => void;
    oninspect: () => void;
    /** A reply is queued or being written for this chat. */
    busy?: boolean;
    /** An arrow key in the empty box; true when the chat used it. */
    onarrow?: (key: 'up' | 'left' | 'right') => boolean;
  }
  let { chatId, draftKey, onsend, ongenerate, onstop, oninspect, busy = false, onarrow }: Props = $props();

  let text = $state('');
  let restored = $state(false);
  let menu = $state(false);
  const coarse = typeof window !== 'undefined' && window.matchMedia('(pointer: coarse)').matches;

  onMount(async () => {
    const saved = await loadDraft(draftKey);
    // Text typed before the draft loaded wins over the stored copy.
    if (saved && !text) text = saved;
    restored = true;
  });

  // "Write my reply for me" lands here, on the device that asked, as text
  // to review before sending.
  onMount(() =>
    queue.onFinished((g) => {
      if (g.chat_id !== chatId || g.kind !== 'impersonate' || !g.output.trim()) return;
      text = text.trim() ? `${text.trimEnd()} ${g.output.trim()}` : g.output.trim();
      saveDraft(draftKey, text);
    }),
  );

  function send() {
    const t = text.trim();
    if (!t) {
      if (busy) return;
      ongenerate('new');
      return;
    }
    onsend(t);
    text = '';
    clearDraft(draftKey);
  }

  function keydown(e: KeyboardEvent) {
    // With nothing typed, arrows act on the chat: Up edits your last message,
    // Left and Right change the last reply's swipe.
    if (!text && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && !e.isComposing) {
      const k = e.key === 'ArrowUp' ? 'up' : e.key === 'ArrowLeft' ? 'left' : e.key === 'ArrowRight' ? 'right' : null;
      if (k && onarrow?.(k)) {
        e.preventDefault();
        return;
      }
    }
    // Phones use the send button; Enter adds a line there.
    if (e.key === 'Enter' && !e.shiftKey && !coarse && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }
</script>

<div class="composer">
  <div class="menu-wrap">
    <button class="icon" aria-label="More actions" aria-expanded={menu} onclick={() => (menu = !menu)}>⋯</button>
    {#if menu}
      <div class="menu" role="menu" {@attach closable(() => (menu = false))}>
        <button role="menuitem" onclick={() => ((menu = false), ongenerate('continue'))}>Continue the last reply</button>
        <button role="menuitem" onclick={() => ((menu = false), ongenerate('impersonate'))}>Write my reply for me</button>
        <button role="menuitem" onclick={() => ((menu = false), oninspect())}>See and edit the prompt…</button>
      </div>
    {/if}
  </div>
  <LiveTextarea
    bind:value={text}
    placeholder={restored ? 'Message (empty sends a new reply request)' : 'Message'}
    oninput={(v) => saveDraft(draftKey, v)}
    onkeydown={keydown}
  />
  {#if busy && !text.trim()}
    <button class="danger send" onclick={onstop}>Stop</button>
  {:else}
    <button class="primary send" onclick={send}>{text.trim() ? 'Send' : 'Reply'}</button>
  {/if}
</div>

<style>
  .composer { display: flex; gap: 6px; align-items: flex-end; padding: 8px; border-top: 1px solid var(--border); background: var(--bg-2); }
  .send { min-height: 40px; }
  .menu-wrap { position: relative; align-self: flex-end; }
  .menu { position: absolute; bottom: 100%; left: 0; display: grid; gap: 4px; background: var(--panel); border: 1px solid var(--border); border-radius: 8px; padding: 6px; width: max-content; z-index: 10; }
  .menu button { text-align: left; }
</style>
