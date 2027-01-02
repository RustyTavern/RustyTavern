<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A dropdown the page draws itself. The Servo window cannot open a native
     <select> picker on macOS or Linux, so every pick list uses this. Values
     are strings; the list is controlled: pick calls onchange and the parent
     decides what to show. -->
<script lang="ts">
  export interface SelectOption {
    value: string;
    label: string;
    disabled?: boolean;
    /** Options with the same group in a row share a heading. */
    group?: string;
  }
  interface Props {
    options: SelectOption[];
    value: string;
    onchange: (value: string) => void;
    label?: string;
    describedby?: string;
    disabled?: boolean;
    class?: string;
    testid?: string;
  }
  let { options, value, onchange, label, describedby, disabled = false, class: cls = '', testid }: Props = $props();

  const listId = `select-${Math.random().toString(36).slice(2)}`;
  let open = $state(false);
  let active = $state(0);
  let btn: HTMLButtonElement | undefined = $state();
  let list: HTMLUListElement | undefined = $state();
  let pos = $state({ left: 0, top: 0, width: 0, maxHeight: 280, up: false });

  const current = $derived(options.find((o) => o.value === value) ?? (options.some((o) => o.value === '') ? undefined : options[0]));

  function place() {
    if (!btn) return;
    const r = btn.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - 8;
    const above = r.top - 8;
    const up = below < 160 && above > below;
    // A list wider than its button moves left instead of leaving the window.
    const room = document.documentElement.clientWidth - 8 - (list?.offsetWidth ?? r.width);
    const left = Math.max(8, Math.min(r.left, room));
    pos = { left, top: up ? r.top : r.bottom, width: r.width, maxHeight: Math.min(320, Math.max(120, up ? above : below)), up };
  }

  function show() {
    if (disabled) return;
    place();
    const i = options.findIndex((o) => o.value === value && !o.disabled);
    active = i >= 0 ? i : options.findIndex((o) => !o.disabled);
    open = true;
    // The list's own width is known only once it is drawn.
    queueMicrotask(() => {
      place();
      list?.querySelector('.active')?.scrollIntoView({ block: 'nearest' });
    });
  }

  function close(refocus = false) {
    open = false;
    if (refocus) btn?.focus();
  }

  // The highlight follows the pointer only when it moves: a list that opens
  // under a resting pointer fires mouseenter and would undo an arrow key.
  function pick(o: SelectOption) {
    if (o.disabled) return;
    close(true);
    if (o.value !== value) onchange(o.value);
  }

  function step(dir: 1 | -1) {
    let i = active;
    for (let n = 0; n < options.length; n++) {
      i = (i + dir + options.length) % options.length;
      if (!options[i]!.disabled) break;
    }
    active = i;
    queueMicrotask(() => list?.querySelector('.active')?.scrollIntoView({ block: 'nearest' }));
  }

  function key(e: KeyboardEvent) {
    if (!open) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Enter' || e.key === ' ') {
        show();
        e.preventDefault();
      }
      return;
    }
    if (e.key === 'ArrowDown') step(1);
    else if (e.key === 'ArrowUp') step(-1);
    else if (e.key === 'Home') active = options.findIndex((o) => !o.disabled);
    else if (e.key === 'End') active = options.map((o) => !o.disabled).lastIndexOf(true);
    else if (e.key === 'Enter' || e.key === ' ') {
      const o = options[active];
      if (o) pick(o);
    } else if (e.key === 'Escape') {
      // Keeps an enclosing dialog open: this Escape only closes the list.
      e.stopPropagation();
      close(true);
    } else if (e.key === 'Tab') close();
    else if (e.key.length === 1) {
      const c = e.key.toLowerCase();
      const from = active + 1;
      const hit = [...options.keys()].map((n) => (from + n) % options.length).find((n) => !options[n]!.disabled && options[n]!.label.toLowerCase().startsWith(c));
      if (hit !== undefined) active = hit;
      else return;
    } else return;
    e.preventDefault();
  }

  // A scroll anywhere (also the one a shrinking page fires a frame after the
  // list opened) moves the button, so the list follows it instead of closing.
  function moved(e: Event) {
    if (!open || list?.contains(e.target as Node)) return;
    place();
  }

  function outside(e: Event) {
    if (!open) return;
    const n = e.target as Node;
    if (btn?.contains(n) || list?.contains(n)) return;
    close();
  }
</script>

<svelte:window onpointerdown={outside} onresize={() => open && place()} onscrollcapture={moved} />

<button
  bind:this={btn}
  type="button"
  class={['select', cls]}
  role="combobox"
  aria-haspopup="listbox"
  aria-expanded={open}
  aria-controls={listId}
  aria-label={label}
  aria-describedby={describedby}
  data-testid={testid}
  {disabled}
  onclick={() => (open ? close() : show())}
  onkeydown={key}
>
  <span class="text">{current?.label ?? ''}</span>
</button>
{#if open}
  <ul
    bind:this={list}
    role="listbox"
    id={listId}
    aria-label={label}
    class="select-list"
    style:left="{pos.left}px"
    style:min-width="{pos.width}px"
    style:max-height="{pos.maxHeight}px"
    style:top={pos.up ? undefined : `${pos.top}px`}
    style:bottom={pos.up ? `${window.innerHeight - pos.top}px` : undefined}
  >
    {#each options as o, i (o.value + ':' + i)}
      {#if o.group && o.group !== options[i - 1]?.group}<li role="presentation" class="head">{o.group}</li>{/if}
      <li role="option" aria-selected={o.value === value} aria-disabled={o.disabled} class={{ active: i === active, chosen: o.value === value, off: o.disabled }}>
        <button type="button" tabindex="-1" disabled={o.disabled} onmousedown={(e) => e.preventDefault()} onmousemove={() => active !== i && (active = i)} onclick={() => pick(o)}>{o.label}</button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .select { display: inline-flex; align-items: center; gap: 6px; max-width: 100%; text-align: left; background: var(--bg-2); padding: 8px 10px; min-height: 0; }
  .select:not(:hover) { border-color: var(--field-border); }
  .select::after { content: ''; flex: none; width: 6px; height: 6px; margin-left: auto; border-right: 2px solid var(--muted); border-bottom: 2px solid var(--muted); transform: translateY(-2px) rotate(45deg); }
  .text { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .select-list { position: fixed; width: max-content; max-width: calc(100% - 16px); z-index: 1000; list-style: none; margin: 2px 0; padding: 4px 0; overflow: auto; background: var(--bg); border: 1px solid var(--border); border-radius: var(--radius-md); box-shadow: 0 4px 16px var(--shadow); }
  li { padding: 0 6px; }
  .head { padding: 6px 6px 2px; font-size: var(--text-sm); font-weight: 600; opacity: 0.75; text-transform: uppercase; letter-spacing: 0.04em; }
  li button { display: block; width: 100%; text-align: left; background: none; border: none; padding: 6px; min-height: 0; border-radius: var(--radius-sm); cursor: pointer; overflow-wrap: anywhere; }
  li.active > button { background: var(--panel); }
  li.chosen > button { color: var(--accent); }
  li.off > button { opacity: 0.5; cursor: default; }
</style>
