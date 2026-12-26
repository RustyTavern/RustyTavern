<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The frame of a plain settings page: its name, then its sections. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  let { title, children }: { title: string; children: Snippet } = $props();
</script>

<div class="frame">
  <h1>{title}</h1>
  {@render children()}
</div>

<style>
  .frame { padding: 16px; max-width: 640px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  .frame :global {
    h2 { margin: 0 0 6px; font-size: var(--text-base); }
    section { display: grid; gap: 6px; }
    p { margin: 0; }
    .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
    .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
    .small { font-size: var(--text-sm); }
  }
</style>
