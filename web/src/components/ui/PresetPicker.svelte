<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A searchable preset list grouped by section (PRM-06). Typing filters by
     name or section; arrow keys and Enter pick. -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import { groupPresets, type PresetSummary } from '../../lib/settings/presets';

  interface Props {
    presets: PresetSummary[];
    value: number | null;
    label: string;
    /** Offers a "None" entry that picks `null`. */
    none?: boolean;
    /** The text of the "None" entry. */
    noneLabel?: string;
    onpick: (id: number | null) => void;
  }
  let { presets, value, label, none = false, noneLabel, onpick }: Props = $props();

  const listId = `presets-${Math.random().toString(36).slice(2)}`;
  let q = $state('');
  let open = $state(false);
  let active = $state(0);

  const groups = $derived(groupPresets(presets, q));
  /** Every pickable row in display order, for the arrow keys. */
  const flat = $derived<(number | null)[]>([...(none && !q.trim() ? [null] : []), ...groups.flatMap((g) => g.items.map((p) => p.id))]);
  const current = $derived(presets.find((p) => p.id === value));

  function pick(id: number | null) {
    open = false;
    q = '';
    if (id !== value) onpick(id);
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      open = true;
      active = Math.min(active + 1, flat.length - 1);
      e.preventDefault();
    } else if (e.key === 'ArrowUp') {
      active = Math.max(active - 1, 0);
      e.preventDefault();
    } else if (e.key === 'Enter' && open && active < flat.length) {
      pick(flat[active]!);
      e.preventDefault();
    } else if (e.key === 'Escape' && open) {
      open = false;
      e.preventDefault();
    }
  }
</script>

<div class="picker">
  <input
    type="search"
    role="combobox"
    aria-label={label}
    aria-expanded={open}
    aria-controls={listId}
    placeholder={current ? current.name : none ? (noneLabel ?? t('settings.presets.none')) : t('settings.presets.search')}
    bind:value={q}
    onfocus={() => (open = true)}
    onclick={() => (open = true)}
    oninput={() => {
      open = true;
      active = 0;
    }}
    onkeydown={key}
    onblur={() => setTimeout(() => (open = false), 150)}
  />
  {#if current}<div class="current small" title={current.name}>{current.section ? `${current.section} / ${current.name}` : current.name}</div>{/if}
  {#if open}
    <ul role="listbox" id={listId} aria-label={label}>
      {#if none && !q.trim()}
        <li role="option" aria-selected={value === null} class={{ active: active === 0, chosen: value === null }}>
          <button type="button" onmousedown={(e) => e.preventDefault()} onclick={() => pick(null)}>{noneLabel ?? t('settings.presets.none')}</button>
        </li>
      {/if}
      {#each groups as g (g.section)}
        <li role="presentation">
          {#if g.section}<div class="head small">{g.section}</div>{/if}
          <ul role="group" aria-label={g.section || label}>
            {#each g.items as p (p.id)}
              <li role="option" aria-selected={p.id === value} class={{ active: flat[active] === p.id, chosen: p.id === value }}>
                <button type="button" onmousedown={(e) => e.preventDefault()} onclick={() => pick(p.id)}>{p.name}</button>
              </li>
            {/each}
          </ul>
        </li>
      {:else}
        <li class="muted small">{q.trim() ? t('settings.presets.noMatch', { query: q }) : t('settings.presets.empty')}</li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .picker { position: relative; min-width: 220px; flex: 1; }
  .picker input { width: 100%; box-sizing: border-box; }
  .current { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; opacity: 0.8; }
  .small { font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; }
  ul[role='listbox'] { position: absolute; z-index: 5; left: 0; right: 0; top: 100%; max-height: 320px; overflow: auto; margin: 2px 0 0; padding: 4px 0; background: var(--bg); border: 1px solid var(--border); border-radius: var(--radius-md); box-shadow: 0 4px 16px var(--shadow); }
  li { padding: 0 6px; }
  li li { padding: 0; }
  li.muted { padding: 4px 8px; }
  .head { padding: 6px 6px 2px; font-weight: 600; opacity: 0.75; text-transform: uppercase; letter-spacing: 0.04em; }
  li button { display: block; width: 100%; text-align: left; background: none; border: none; padding: 4px 6px; border-radius: var(--radius-sm); cursor: pointer; color: inherit; font: inherit; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  li.active > button, li button:hover { background: var(--panel); }
  li.chosen > button { color: var(--accent); }
</style>
