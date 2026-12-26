<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The values replies are written with (GEN-05, SYS-17): for all chats, a
     connection or a preset. The common ones come first. -->
<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import PickedPlace from './PickedPlace.svelte';
  import PickedRow from './PickedRow.svelte';
  import SettingFold from '../ui/SettingFold.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { changedValue, SECTIONS, valueSet, type Field } from '../../lib/settings/generationFields';
  import { Picked } from '../../lib/settings/picked.svelte';
  import { wanted } from '../../lib/settings/wanted.svelte';

  const picked = new Picked();
  onMount(() => picked.start());

  // Another page asked for a place. This page may have been open already.
  $effect(() => {
    const place = wanted.replies;
    if (place === null) return;
    wanted.replies = null;
    void untrack(() => picked.pick(place));
  });

  const changed = (fields: Field[]) => fields.filter((f) => (picked.all ? changedValue(picked.settings.entries, f) : valueSet(picked.settings.entries, f.key)) !== null).length;
</script>

<div class="replies">
  <h1>{t('settings.index.page.replies')}</h1>
  <p class="muted">{t('settings.generation.intro')}</p>
  <section><PickedPlace {picked} setting="replies.place" /></section>
  {#if !picked.ready}
    <p class="muted">{t('common.state.loading')}</p>
  {:else}
    {#key picked.settings}
      {#each SECTIONS as s (s.id)}
        <section aria-labelledby={s.fold ? undefined : `replies-${s.id}`}>
          {#if s.fold}
            <SettingFold id="replies.{s.id}" title={t(s.title)} count={s.fields.length} changed={changed(s.fields)}>
              {#each s.fields as f (f.key)}<PickedRow {picked} field={f} />{/each}
            </SettingFold>
          {:else}
            <h2 id="replies-{s.id}">{t(s.title)}</h2>
            {#each s.fields as f (f.key)}<PickedRow {picked} field={f} />{/each}
          {/if}
        </section>
      {/each}
    {/key}
  {/if}
</div>

<style>
  .replies { padding: 16px; max-width: 760px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0; padding: 12px 0 8px; font-size: var(--text-base); }
  p { margin: 0; }
  section { min-width: 0; padding: 0 16px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  h2 ~ :global(.setting), section :global(details .setting) { border-top: 1px solid var(--border); }
</style>
