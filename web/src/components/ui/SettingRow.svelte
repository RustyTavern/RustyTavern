<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One setting: its name, a line of help and its control. One that has a
     value of its own says so and has a button that drops it. -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import InfoPopover from './InfoPopover.svelte';

  /** `id` goes on the control, `describedby` ties the texts of the row to it. */
  type ForControl = { id: string; describedby: string | undefined };

  interface Props {
    setting: string;
    name: string;
    help?: string;
    /** A longer text behind a button at the name. */
    about?: string;
    /** What else to know about its value now. */
    note?: string;
    /** Said after the control, such as "messages". */
    unit?: string;
    /** The control is wide and goes under the name. */
    wide?: boolean;
    /** The control names itself: it is not one a label can point to. */
    named?: boolean;
    /** Present when the setting has a value of its own. */
    own?: { note: string; action: string; label: string; drop: () => unknown } | null;
    field: Snippet<[ForControl]>;
  }
  let { setting, name, help, about, note, unit, wide = false, named = false, own = null, field }: Props = $props();

  const id = $props.id();
  const describedby = $derived([unit && `${id}-unit`, help && `${id}-help`, note && `${id}-note`, own && `${id}-own`].filter(Boolean).join(' ') || undefined);
  let holder = $state<HTMLElement>();

  function drop() {
    // The button goes away with the value, so the control gets the focus.
    holder?.querySelector<HTMLElement>('input, textarea, button')?.focus();
    void own?.drop();
  }
</script>

<div class={['setting', { wide }]} data-setting={setting}>
  <div class="what">
    <div class="name">
      {#if named}<span aria-hidden="true">{name}</span>{:else}<label for={id}>{name}</label>{/if}
      {#if about}<InfoPopover {name} text={about} />{/if}
    </div>
    {#if help}<p class="muted small" id="{id}-help">{help}</p>{/if}
    {#if note}<p class="small" id="{id}-note">{note}</p>{/if}
    {#if own}
      <p class="own small">
        <span id="{id}-own">{own.note}</span>
        <button aria-label={own.label} title={own.label} onclick={drop}>{own.action}</button>
      </p>
    {/if}
  </div>
  <div class="control" bind:this={holder}>
    {@render field({ id, describedby })}
    {#if unit}<span class="muted small" id="{id}-unit">{unit}</span>{/if}
  </div>
</div>

<style>
  .setting { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 20px; padding: 12px 0; min-width: 0; }
  .what { flex: 1 1 200px; min-width: 0; display: grid; gap: 2px; overflow-wrap: anywhere; }
  .name { display: flex; align-items: center; gap: 2px; }
  .control { max-width: 100%; display: flex; align-items: center; gap: 8px; }
  .wide .what, .wide .control { flex: 1 1 100%; }
  .wide .control > :global(*) { flex: 1; min-width: 0; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .own { display: flex; flex-wrap: wrap; gap: 4px 10px; align-items: center; margin-top: 2px; }
  .own button { min-height: 28px; padding: 2px 10px; }
</style>
