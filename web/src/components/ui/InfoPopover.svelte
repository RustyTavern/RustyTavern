<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A small info button that opens a text popover. Works by mouse, touch and
     keyboard: Enter or Space opens, Esc closes and returns focus, a tap
     outside closes. The popover is fixed and clamped to the viewport so it
     never clips on a phone. -->
<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { name, text }: { name: string; text: string } = $props();

  const uid = $props.id();
  let open = $state(false);
  let btn = $state<HTMLButtonElement>();
  let pop = $state<HTMLDivElement>();
  let pos = $state({ left: 8, top: 0 });

  async function place() {
    await tick();
    if (!btn || !pop) return;
    const b = btn.getBoundingClientRect();
    const w = Math.min(320, window.innerWidth - 16);
    const left = Math.max(8, Math.min(b.left, window.innerWidth - w - 8));
    let top = b.bottom + 6;
    const h = pop.offsetHeight;
    if (top + h > window.innerHeight - 8) top = Math.max(8, b.top - h - 6);
    pos = { left, top };
  }

  function toggle() {
    open = !open;
    if (open) void place();
  }

  function close(refocus: boolean) {
    open = false;
    if (refocus) btn?.focus();
  }

  $effect(() => {
    if (!open) return;
    const away = (e: Event) => {
      const n = e.target as Node;
      if (!btn?.contains(n) && !pop?.contains(n)) close(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        close(true);
      }
    };
    const move = () => void place();
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', key, true);
    window.addEventListener('resize', move);
    window.addEventListener('scroll', move, true);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('keydown', key, true);
      window.removeEventListener('resize', move);
      window.removeEventListener('scroll', move, true);
    };
  });
</script>

<button bind:this={btn} type="button" class="info" aria-label={t('settings.generation.infoLabel', { name })} aria-expanded={open} aria-controls={open ? uid : undefined} aria-describedby={open ? uid : undefined} onclick={toggle}>
  <Icon name="info" size={16} />
</button>
{#if open}
  <div bind:this={pop} id={uid} class="pop" role="note" style:left="{pos.left}px" style:top="{pos.top}px">{text}</div>
{/if}

<style>
  .info { display: inline-flex; align-items: center; justify-content: center; min-width: 28px; min-height: 28px; padding: 0; background: transparent; border: 0; border-radius: var(--radius-md); color: var(--muted); vertical-align: middle; }
  .info:hover, .info[aria-expanded='true'] { color: var(--text); background: var(--panel-2); }
  .pop { position: fixed; z-index: 60; width: min(320px, calc(100vw - 16px)); box-sizing: border-box; padding: 10px 12px; background: var(--panel-2); color: var(--text); border: 1px solid var(--border); border-radius: var(--radius-md); font-size: var(--text-md); line-height: 1.4; box-shadow: 0 6px 20px var(--shadow); }
</style>
