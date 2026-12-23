<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import { renderBlock } from '../../lib/chat/markdown';

  let { src }: { src: string } = $props();
  // Parsed only when this block's own text changes (CHAT-19).
  const html = $derived(renderBlock(src, (key) => app.userSettings[key]?.value === true));

  // The images, videos and buttons are in the rendered text, so their
  // events are caught here. `error` does not bubble, only capture sees it.
  function media(el: HTMLElement) {
    const click = (e: MouseEvent) => {
      const key = (e.target as Element).closest<HTMLElement>('[data-media-site]')?.dataset.mediaSite;
      if (!key) return;
      // The button may sit in a link.
      e.preventDefault();
      void app.setUserSetting(key, true);
    };
    const failed = (e: Event) => (e.target as Element).closest('.media')?.classList.add('failed');
    el.addEventListener('click', click);
    el.addEventListener('error', failed, true);
    return () => {
      el.removeEventListener('click', click);
      el.removeEventListener('error', failed, true);
    };
  }
</script>

<!-- markdown-it runs with html disabled, so message text cannot inject markup. -->
<div class="block" {@attach media}>{@html html}</div>

<style>
  .block :global(p:last-child), .block :global(ul:last-child), .block :global(ol:last-child), .block :global(pre:last-child) { margin-bottom: 0; }
  :global(.block + .block) { margin-top: 0.6em; }
</style>
