<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
</script>

<div class="toasts" aria-live="polite">
  {#each app.toasts as t (t.id)}
    <div class={['toast', { err: t.kind === 'error' }]}>
      {t.text}
      {#if t.action}
        <button
          class="act"
          onclick={() => {
            t.action?.run();
            app.toasts = app.toasts.filter((x) => x.id !== t.id);
          }}>{t.action.label}</button
        >
      {/if}
    </div>
  {/each}
</div>

<style>
  .toasts { position: fixed; right: 12px; bottom: calc(70px + var(--kb)); display: grid; gap: 8px; z-index: 40; max-width: min(420px, calc(100% - 24px)); }
  .toast { background: var(--panel-2); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px 12px; box-shadow: 0 4px 16px var(--shadow); }
  /* On phones the composer sits at the bottom, so toasts go to the top where they never cover it. */
  @media (max-width: 640px) {
    .toasts { top: calc(8px + env(safe-area-inset-top, 0px)); bottom: auto; right: 12px; left: 12px; max-width: none; pointer-events: none; }
    .toast { pointer-events: auto; }
  }
  .act { margin-left: 8px; background: none; border: none; color: var(--accent); font-weight: 600; cursor: pointer; padding: 0; }
  .toast.err { border-color: var(--danger); }
</style>
