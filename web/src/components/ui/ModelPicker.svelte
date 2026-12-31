<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A searchable model list: OpenAI-compatible services list hundreds of
     models, too many for a plain select. Picking one calls onpick. -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  interface Props {
    models: { value: string; label: string }[];
    value: string;
    label: string;
    onpick: (m: string) => void;
  }
  let { models, value, label, onpick }: Props = $props();

  const SHOWN = 50;
  const listId = `models-${Math.random().toString(36).slice(2)}`;
  let q = $state('');
  let open = $state(false);
  let active = $state(0);

  const matches = $derived.by(() => {
    const words = q.trim().toLowerCase().split(/\s+/).filter(Boolean);
    return models.filter((m) => words.every((w) => m.label.toLowerCase().includes(w)));
  });

  const current = $derived(models.find((m) => m.value === value)?.label ?? value);

  function pick(m: string) {
    open = false;
    q = '';
    if (m !== value) onpick(m);
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      open = true;
      active = Math.min(active + 1, Math.min(matches.length, SHOWN) - 1);
      e.preventDefault();
    } else if (e.key === 'ArrowUp') {
      active = Math.max(active - 1, 0);
      e.preventDefault();
    } else if (e.key === 'Enter' && open && matches[active]) {
      pick(matches[active]!.value);
      e.preventDefault();
    } else if (e.key === 'Escape' && open) {
      // Close the list only, not the dialog around it.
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
    placeholder={current || t('shell.picker.searchModels')}
    bind:value={q}
    onfocus={() => (open = true)}
    oninput={() => {
      open = true;
      active = 0;
    }}
    onkeydown={key}
    onblur={() => setTimeout(() => (open = false), 150)}
  />
  {#if current}<div class="current small" title={current}>{current}</div>{/if}
  {#if open}
    <ul role="listbox" id={listId}>
      {#each matches.slice(0, SHOWN) as { value: m, label: name }, i (m)}
        <li role="option" aria-selected={m === value} class={{ active: i === active, chosen: m === value }}>
          <button type="button" onmousedown={(e) => e.preventDefault()} onclick={() => pick(m)}>{name}</button>
        </li>
      {:else}
        <li class="muted small">{t('shell.picker.noModel', { query: q })}</li>
      {/each}
      {#if matches.length > SHOWN}<li class="muted small">{t('shell.picker.moreModels', { count: matches.length - SHOWN })}</li>{/if}
    </ul>
  {/if}
</div>

<style>
  .picker { position: relative; min-width: 220px; flex: 1; }
  .picker input { width: 100%; box-sizing: border-box; }
  .current { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; opacity: 0.8; }
  .small { font-size: var(--text-sm); }
  ul { position: absolute; z-index: 5; left: 0; right: 0; top: 100%; max-height: 280px; overflow: auto; margin: 2px 0 0; padding: 4px 0; list-style: none; background: var(--bg); border: 1px solid var(--border); border-radius: var(--radius-md); box-shadow: 0 4px 16px var(--shadow); }
  li { padding: 0 6px; }
  li.muted { padding: 4px 8px; }
  li button { display: block; width: 100%; text-align: left; background: none; border: none; padding: 4px 6px; border-radius: var(--radius-sm); cursor: pointer; color: inherit; font: inherit; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  li.active button, li button:hover { background: var(--panel); }
  li.chosen button { color: var(--accent); }
</style>
