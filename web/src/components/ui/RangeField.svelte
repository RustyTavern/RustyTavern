<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A slider with an exact number beside it (UI-12): dragging is quick,
     typing gives the exact value, and both stay in step. -->
<script lang="ts">
  interface Props {
    label: string;
    value: number;
    min: number;
    max: number;
    step?: number;
    unit?: string;
    onchange?: (v: number) => void;
  }
  let { label, value = $bindable(), min, max, step = 1, unit = '', onchange }: Props = $props();
  const id = `rf-${Math.random().toString(36).slice(2, 8)}`;

  function set(v: number) {
    if (!Number.isFinite(v)) return;
    const clamped = Math.min(max, Math.max(min, v));
    const decimals = (String(step).split('.')[1] ?? '').length;
    value = Number(clamped.toFixed(decimals));
    onchange?.(value);
  }
</script>

<div class="rf">
  <label for={id}>{label}</label>
  <input type="range" {min} {max} {step} {value} oninput={(e) => set(Number(e.currentTarget.value))} aria-labelledby={id} />
  <span class="num">
    <input {id} type="number" inputmode="decimal" {min} {max} {step} {value} onchange={(e) => set(Number(e.currentTarget.value))} />
    {#if unit}<span class="muted">{unit}</span>{/if}
  </span>
</div>

<style>
  .rf { display: grid; grid-template-columns: 1fr auto; gap: 4px 10px; align-items: center; }
  label { grid-column: 1 / -1; font-size: var(--text-md); color: var(--muted); }
  input[type='range'] { width: 100%; accent-color: var(--accent); }
  .num { display: inline-flex; align-items: center; gap: 4px; }
  .num input { width: 5.5em; }
</style>
