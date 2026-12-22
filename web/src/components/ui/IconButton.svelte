<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A button that shows only an icon. `label` is its name for screen
     readers and, unless `hint` says more, its tooltip. -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon, { type IconName } from './Icon.svelte';

  interface Props {
    icon: IconName;
    label: string;
    hint?: string;
    danger?: boolean;
    pressed?: boolean;
    disabled?: boolean;
    onclick: () => void;
    /** Short text beside the icon, such as a count. */
    children?: Snippet;
  }
  let { icon, label, hint, danger = false, pressed, disabled = false, onclick, children }: Props = $props();
</script>

<button type="button" class={['ib', { danger, on: pressed }]} aria-label={label} title={hint ?? label} aria-pressed={pressed} {disabled} {onclick}>
  <Icon name={icon} />{#if children}<span class="extra">{@render children()}</span>{/if}
</button>

<style>
  /* 36 px keeps the touch target usable on a phone while the icon stays small. */
  .ib { display: inline-flex; align-items: center; justify-content: center; gap: 4px; min-width: 36px; min-height: 36px; padding: 0 8px; background: transparent; border: 0; border-radius: var(--radius-md); color: var(--muted); }
  .ib:hover:not(:disabled), .ib.on { color: var(--text); background: var(--panel-2); }
  .ib.danger { color: var(--danger); }
  .ib.danger:hover:not(:disabled) { color: var(--danger); }
  .extra { font-size: var(--text-sm); }
</style>
