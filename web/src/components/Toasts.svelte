<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
</script>

<div class="toasts" aria-live="polite">
  {#each app.toasts as t (t.id)}
    <div class={['toast', { err: t.kind === 'error' }]}>{t.text}</div>
  {/each}
</div>

<style>
  .toasts { position: fixed; right: 12px; bottom: calc(70px + var(--kb)); display: grid; gap: 8px; z-index: 40; max-width: min(420px, calc(100% - 24px)); }
  .toast { background: var(--panel-2); border: 1px solid var(--border); border-radius: 8px; padding: 8px 12px; box-shadow: 0 4px 16px rgb(0 0 0 / 0.4); }
  .toast.err { border-color: var(--danger); }
</style>
