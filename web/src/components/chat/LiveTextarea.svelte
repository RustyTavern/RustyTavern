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
  import { fitHeight } from '../../lib/chat/autosize';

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
    // Measured with the height unset, then set back if the box turns out
    // not to be laid out, so a hidden tab keeps the size it had.
    const before = ta.style.height;
    ta.style.height = 'auto';
    const line = parseFloat(getComputedStyle(ta).lineHeight) || 20;
    const fit = fitHeight(ta.scrollHeight, line, maxRows, ta.getClientRects().length > 0);
    if (!fit) {
      ta.style.height = before;
      return;
    }
    ta.style.height = `${fit.height}px`;
    ta.style.overflowY = fit.scroll ? 'auto' : 'hidden';
    syncScroll();
  }

  // A box filled while hidden, or rewrapped by a new width, is sized again
  // once it has a width to measure at. Only width changes count, so the
  // height this sets does not trigger another pass.
  $effect(() => {
    if (!ta) return;
    let width = -1;
    const ro = new ResizeObserver(([entry]) => {
      const w = entry?.contentRect.width ?? 0;
      if (w === width) return;
      width = w;
      if (w > 0) grow();
    });
    ro.observe(ta);
    return () => ro.disconnect();
  });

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
    font: inherit; font-family: var(--chat-font); font-size: var(--chat-font-size); line-height: 1.45; letter-spacing: normal;
    padding: 8px 10px; border: 1px solid transparent; border-radius: var(--radius-md); margin: 0;
    white-space: pre-wrap; overflow-wrap: break-word; word-break: normal; tab-size: 4;
    /* A classic scrollbar narrows the textarea only, and the two layers would
       wrap differently. Both keep its room, scrolling or not. */
    scrollbar-gutter: stable;
  }
  textarea {
    position: relative; display: block; width: 100%; resize: none; background: transparent;
    color: transparent; caret-color: var(--text); border-color: var(--field-border); overflow-y: auto;
    /* One line at least, whatever a measurement said. */
    min-height: calc(1.45em + 18px);
  }
  /* One line, cut with an ellipsis, so a narrow box never hides a second line. */
  textarea::placeholder { color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  textarea::selection { color: transparent; background: color-mix(in srgb, var(--accent) 35%, transparent); }
  .mirror { position: absolute; inset: 0; overflow: hidden; color: var(--text); pointer-events: none; background: var(--bg-2); }
</style>
