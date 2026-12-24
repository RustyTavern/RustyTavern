<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Wraps one text box and adds a button that opens it full screen and back.
     The box is the same element in both states, so its text, caret and
     focus carry over and nothing is saved or reloaded. Esc and a phone's
     back button close it through the shared back stack. -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { closable } from '../../lib/ui/back.svelte';
  import { trapFocus } from '../../lib/ui/focusTrap';
  import IconButton from './IconButton.svelte';

  interface Props {
    /** Name of the box, shown as the title while it is full screen. */
    label: string;
    /** `corner` floats the button over the box; `beside` puts it next to a one-line box. */
    placement?: 'corner' | 'beside';
    children: Snippet;
  }
  let { label, placement = 'corner', children }: Props = $props();

  let full = $state(false);
  let root: HTMLDivElement | undefined = $state();

  // A classic scrollbar sits at the right edge of the box, where the corner
  // button floats. Measure it so the button and the text padding clear it.
  function trackScrollbar(node: HTMLElement) {
    const area = node.querySelector('textarea');
    if (!area) return;
    const measure = () => node.style.setProperty('--sb', `${Math.max(0, area.offsetWidth - area.clientWidth - 2)}px`);
    const ro = new ResizeObserver(measure);
    ro.observe(area);
    area.addEventListener('input', measure);
    measure();
    return () => {
      ro.disconnect();
      area.removeEventListener('input', measure);
    };
  }

  function toggle() {
    full = !full;
    // The button that was pressed is gone or moved; put the caret back in the box.
    queueMicrotask(() => root?.querySelector('textarea')?.focus());
  }
</script>

<div class={['xb', placement, { full }]} bind:this={root} role={full ? 'dialog' : undefined} aria-modal={full ? 'true' : undefined} aria-label={full ? label : undefined} {@attach trackScrollbar} {@attach full ? closable(() => (full = false)) : undefined} {@attach full ? trapFocus() : undefined}>
  {#if full}
    <div class="head">
      <strong>{label}</strong>
      <IconButton icon="collapse" label={t('common.action.collapse')} onclick={toggle} />
    </div>
  {/if}
  <div class="body">{@render children()}</div>
  {#if !full}
    <span class="btn"><IconButton icon="expand" label={t('common.action.expand', { name: label })} onclick={toggle} /></span>
  {/if}
</div>

<style>
  .xb { --sb: 0px; position: relative; min-width: 0; }
  .xb.beside { display: flex; align-items: flex-end; gap: 2px; flex: 1; }
  .xb.beside .body { flex: 1; min-width: 0; }
  .xb.corner .btn { position: absolute; right: calc(2px + var(--sb, 0px)); bottom: 2px; }
  .xb.corner .btn :global(.ib) { min-width: 32px; min-height: 32px; padding: 0 4px; }
  .xb.corner:not(.full) .body :global(textarea) { padding-right: 34px; }
  .xb.full { position: fixed; align-items: stretch; flex: none; inset: 0 0 var(--kb, 0px) 0; z-index: 80; display: flex; flex-direction: column; background: var(--bg); padding: 8px; gap: 8px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .head strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .xb.full .body { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .xb.full .body :global(textarea) { flex: 1; min-height: 0; height: 100% !important; max-height: none !important; resize: none; overflow-y: auto !important; }
  .xb.full .body :global(.live) { flex: 1; min-height: 0; }
</style>
