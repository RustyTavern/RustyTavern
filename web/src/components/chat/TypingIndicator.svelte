<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  let { names }: { names: string[] } = $props();
  // 'You' means the model is writing the user's own reply (impersonation).
  const label = $derived(
    names.length === 1 && names[0] === 'You' ? 'Writing your reply' : names.length === 1 ? `${names[0]} is writing` : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]} are writing`,
  );
</script>

{#if names.length}
  <div class="typing" role="status" aria-live="polite">
    <span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
    {label}
  </div>
{/if}

<style>
  .typing { display: flex; align-items: center; gap: 8px; padding: 6px 16px; font-size: var(--text-md); color: var(--muted); }
  .dots { display: inline-flex; gap: 3px; }
  .dots i { width: 5px; height: 5px; border-radius: 50%; background: var(--muted); animation: bounce 1.2s infinite; }
  .dots i:nth-child(2) { animation-delay: 0.15s; }
  .dots i:nth-child(3) { animation-delay: 0.3s; }
  @keyframes bounce { 30% { transform: translateY(-3px); opacity: 1; } 0%, 60%, 100% { opacity: 0.4; } }
  @media (prefers-reduced-motion: reduce) { .dots i { animation: none; } }
</style>
