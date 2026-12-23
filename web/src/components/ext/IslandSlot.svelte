<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The place in a panel that a SillyTavern extension's island is laid over
     (lib/ext/islands.svelte.ts). -->
<script lang="ts">
  import { islands } from '../../lib/ext/islands.svelte';
  import { registry } from '../../lib/ext/registry.svelte';

  let { extension }: { extension: string } = $props();
  let slot: HTMLDivElement | undefined = $state();

  /** The banner above the tabs and the keyboard move it without changing its size. */
  const FOLLOW_MS = 250;

  $effect(() => {
    const el = slot;
    // A restarted island is a new frame.
    void registry.status[extension];
    if (!el) return;
    const place = () => islands.place(extension, el.getBoundingClientRect());
    place();
    const sizes = new ResizeObserver(place);
    sizes.observe(el);
    addEventListener('resize', place);
    const timer = setInterval(place, FOLLOW_MS);
    return () => {
      sizes.disconnect();
      removeEventListener('resize', place);
      clearInterval(timer);
      islands.place(extension, null);
    };
  });
</script>

<div class="slot" bind:this={slot} data-testid="island-slot"></div>

<style>
  .slot { height: 100%; min-height: 0; }
</style>
