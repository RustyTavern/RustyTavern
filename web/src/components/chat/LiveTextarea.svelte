<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!--
  A textarea with live markdown coloring laid exactly over it (CHAT-07).
  The coloring comes from the same formatter as posted messages (#356).
  The textarea stays the real input (caret, selection, IME, autocorrect);
  its own text is transparent and the colored copy shows through. Only
  colors differ in the copy, so every glyph sits where the caret expects.
-->
<script lang="ts">
  import { highlightLive } from '../../lib/chat/markdown';

  interface Props {
    value: string;
    placeholder?: string;
    maxRows?: number;
    oninput?: (v: string) => void;
    onkeydown?: (e: KeyboardEvent) => void;
    onfocus?: () => void;
    onblur?: () => void;
    label?: string;
  }

  let {
    value = $bindable(''),
    placeholder = '',
    maxRows = 10,
    oninput,
    onkeydown,
    onfocus,
    onblur,
    label = 'Message',
  }: Props = $props();

  let ta: HTMLTextAreaElement | undefined = $state();
  let mirror: HTMLDivElement | undefined = $state();
  const html = $derived(highlightLive(value));

  function grow() {
    if (!ta) return;
    ta.style.height = 'auto';
    const line = parseFloat(getComputedStyle(ta).lineHeight) || 20;
    const max = line * maxRows + 16;
    ta.style.height = `${Math.min(ta.scrollHeight, max)}px`;
    ta.style.overflowY = ta.scrollHeight > max ? 'auto' : 'hidden';
    syncScroll();
  }

  function syncScroll() {
    if (ta && mirror) mirror.scrollTop = ta.scrollTop;
  }

  $effect(() => {
    void value;
    grow();
  });

  export function focus() {
    ta?.focus();
  }
</script>

<div class="live">
  <div class="mirror md src" bind:this={mirror} aria-hidden="true">{@html html}</div>
  <textarea
    bind:this={ta}
    bind:value
    rows="1"
    {placeholder}
    aria-label={label}
    spellcheck="true"
    oninput={() => {
      grow();
      oninput?.(value);
    }}
    onscroll={syncScroll}
    {onkeydown}
    {onfocus}
    {onblur}
  ></textarea>
</div>

<style>
  .live { position: relative; flex: 1; min-width: 0; }
  textarea, .mirror {
    font: inherit; font-size: var(--chat-font-size); line-height: 1.45; letter-spacing: normal;
    padding: 8px 10px; border: 1px solid transparent; border-radius: 8px; margin: 0;
    white-space: pre-wrap; overflow-wrap: break-word; word-break: normal; tab-size: 4;
  }
  textarea {
    position: relative; display: block; width: 100%; resize: none; background: transparent;
    color: transparent; caret-color: var(--text); border-color: var(--border); overflow-y: auto;
  }
  textarea::placeholder { color: var(--muted); }
  textarea::selection { color: transparent; background: rgb(122 162 247 / 0.35); }
  .mirror { position: absolute; inset: 0; overflow: hidden; color: var(--text); pointer-events: none; background: var(--bg-2); }
</style>
