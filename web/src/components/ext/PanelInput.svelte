<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A text box or slider in an extension's panel. The extension hears of a
     value when the user is done with it, and a render that comes while they
     are still typing or dragging does not replace what they see. -->
<script lang="ts">
  import type { Node } from '../../lib/ext/validate';

  type Field = Extract<Node, { type: 'input' | 'slider' }>;
  let { node, onchange }: { node: Field; onchange: (value: string | number) => void } = $props();

  /** What the user entered is on show, until the extension answers it. */
  let entered = $state(false);
  let mine = $state<string | number>('');
  let focused = false;
  /** How long a `live` box waits after the last key, in ms. */
  const PAUSE = 600;
  let pause: ReturnType<typeof setTimeout> | undefined;
  /** Typed, and not handed over yet. */
  let unsent = false;
  /** A render came after the last value was handed over. */
  let answered = false;
  const shown = $derived(entered ? mine : node.value);
  const id = $props.id();

  function edit(value: string | number) {
    entered = true;
    mine = value;
    clearTimeout(pause);
    unsent = node.type === 'input' && node.live === true;
    if (unsent) pause = setTimeout(() => done(mine), PAUSE);
  }
  function done(value: string | number) {
    clearTimeout(pause);
    unsent = false;
    answered = false;
    if (value !== node.value) onchange(value);
  }
  function blur() {
    focused = false;
    if (answered) entered = false;
  }
  $effect(() => {
    void node;
    answered = true;
    if (!focused) entered = false;
  });
  // Leaving the panel within the pause must not drop the last words.
  $effect(() => () => {
    clearTimeout(pause);
    if (unsent) onchange(mine);
  });
  function text(e: Event) {
    return (e.currentTarget as HTMLInputElement | HTMLTextAreaElement).value;
  }
</script>

<div class="field">
  <label class="muted" for={id}>{node.label}</label>
  {#if node.type === 'slider'}
    <span class="slider">
      <input
        {id}
        type="range"
        min={node.min}
        max={node.max}
        step={node.step ?? 1}
        value={shown}
        disabled={node.disabled}
        oninput={(e) => edit(Number(text(e)))}
        onchange={(e) => done(Number(text(e)))}
        onfocus={() => (focused = true)} onblur={blur}
      />
      <output for={id}>{shown}</output>
    </span>
  {:else if node.multiline}
    <textarea {id} rows={node.rows ?? 4} value={String(shown)} placeholder={node.placeholder} disabled={node.disabled} oninput={(e) => edit(text(e))} onchange={(e) => done(text(e))} onfocus={() => (focused = true)} onblur={blur}></textarea>
  {:else}
    <input {id} type="text" autocomplete="off" value={shown} placeholder={node.placeholder} disabled={node.disabled} oninput={(e) => edit(text(e))} onchange={(e) => done(text(e))} onfocus={() => (focused = true)} onblur={blur} />
  {/if}
</div>

<style>
  .field { display: grid; gap: 4px; font-size: var(--text-md); min-width: 0; }
  input[type='text'], textarea { width: 100%; box-sizing: border-box; }
  .slider { display: grid; grid-template-columns: 1fr auto; gap: 10px; align-items: center; }
  input[type='range'] { width: 100%; accent-color: var(--accent); }
</style>
