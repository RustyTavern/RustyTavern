<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Search and pick characters. Shows at most 100 matches at a time so a
     library of thousands stays quick. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { avatarUrl, listCharacters, matches, type CharacterPick } from '../lib/chat/characters';

  interface Props {
    /** Ids already chosen (shown ticked) or to leave out. */
    selected?: number[];
    exclude?: number[];
    multiple?: boolean;
    onpick: (c: CharacterPick, on: boolean) => void;
  }
  let { selected = [], exclude = [], multiple = false, onpick }: Props = $props();

  const SHOW = 100;
  let all = $state<CharacterPick[] | null>(null);
  let q = $state('');
  let error = $state('');

  onMount(async () => {
    try {
      all = await listCharacters();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  });

  const found = $derived((all ?? []).filter((c) => !exclude.includes(c.id) && matches(c, q)));
</script>

<div class="picker">
  <input type="search" placeholder={t('shell.picker.search')} bind:value={q} aria-label={t('shell.picker.search')} />
  <div class="list" role="listbox" aria-multiselectable={multiple}>
    {#if error}
      <p class="error">{error}</p>
    {:else if all === null}
      <p class="muted">{t('shell.picker.loading')}</p>
    {:else}
      {#each found.slice(0, SHOW) as c (c.id)}
        <button role="option" aria-selected={selected.includes(c.id)} class={{ on: selected.includes(c.id) }} onclick={() => onpick(c, !selected.includes(c.id))}>
          {#if avatarUrl(c.image)}<img src={avatarUrl(c.image)} alt="" loading="lazy" width="32" height="32" />{:else}<span class="ph" aria-hidden="true">{c.name.slice(0, 1)}</span>{/if}
          <span class="name">{c.name}</span>
          {#if multiple && selected.includes(c.id)}<span aria-hidden="true">✓</span>{/if}
        </button>
      {:else}
        <p class="muted">{q ? t('shell.picker.noMatch', { query: q }) : app.stEnabled ? t('shell.picker.none') : t('shell.picker.noneCore')}</p>
      {/each}
      {#if found.length > SHOW}<p class="muted small">{t('shell.picker.more', { count: found.length - SHOW })}</p>{/if}
    {/if}
  </div>
</div>

<style>
  .picker { display: grid; gap: 6px; min-height: 0; }
  .list { display: grid; gap: 2px; max-height: 45vh; overflow-y: auto; align-content: start; }
  .list button { display: flex; gap: 8px; align-items: center; text-align: left; background: none; border: 1px solid transparent; padding: 4px 6px; border-radius: var(--radius-sm); }
  .list button:hover { background: var(--bg-2); }
  .list button.on { border-color: var(--accent); }
  img, .ph { width: 32px; height: 32px; border-radius: 50%; object-fit: cover; flex: none; }
  .ph { display: grid; place-items: center; background: var(--bg-2); font-weight: 600; }
  .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .small { font-size: var(--text-sm); margin: 0; }
</style>
