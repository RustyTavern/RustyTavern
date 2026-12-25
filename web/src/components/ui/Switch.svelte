<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- An on/off switch: a checkbox underneath, so a label, the space bar and
     screen readers work as they do for one. -->
<script lang="ts">
  interface Props {
    id?: string;
    checked: boolean;
    describedby?: string;
    onchange: (el: HTMLInputElement) => void;
  }
  let { id, checked, describedby, onchange }: Props = $props();
</script>

<input {id} type="checkbox" role="switch" {checked} aria-describedby={describedby} onchange={(e) => onchange(e.currentTarget)} />

<style>
  input { appearance: none; display: block; box-sizing: border-box; width: 48px; height: 28px; margin: 0; padding: 3px; border: 1px solid var(--muted); border-radius: var(--radius-pill); background: var(--bg-2); cursor: pointer; }
  input::before { content: ''; display: block; width: 20px; height: 20px; border-radius: var(--radius-pill); background: var(--muted); }
  input:checked { background: var(--accent-2); border-color: var(--accent); }
  input:checked::before { margin-left: auto; background: var(--on-accent); }
  /* Forced colors paint over both backgrounds, so on and off would look alike. */
  @media (forced-colors: active) {
    input { appearance: auto; width: 24px; height: 24px; }
    input::before { content: none; }
  }
</style>
