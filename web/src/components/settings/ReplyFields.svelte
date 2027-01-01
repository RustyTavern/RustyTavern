<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The values replies are written with, for the picked place. Made anew for
     each place. -->
<script lang="ts">
  import PickedRow from './PickedRow.svelte';
  import SettingFold from '../ui/SettingFold.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { changedValue, SECTIONS, valueSet, type Field } from '../../lib/settings/generationFields';
  import type { Picked } from '../../lib/settings/picked.svelte';

  let { picked }: { picked: Picked } = $props();
  const id = $props.id();

  const changed = (fields: Field[]) => fields.filter((f) => (picked.all ? changedValue(picked.settings.entries, f) : valueSet(picked.settings.entries, f.key)) !== null).length;
</script>

{#each SECTIONS as s (s.id)}
  <section aria-labelledby={s.fold ? undefined : `${id}-${s.id}`}>
    {#if s.fold}
      <SettingFold id="replies.{s.id}" title={t(s.title)} count={s.fields.length} changed={changed(s.fields)}>
        {#each s.fields as f (f.key)}<PickedRow {picked} field={f} />{/each}
      </SettingFold>
    {:else}
      <h2 id="{id}-{s.id}">{t(s.title)}</h2>
      {#each s.fields as f (f.key)}<PickedRow {picked} field={f} />{/each}
    {/if}
  </section>
{/each}

<style>
  h2 { margin: 0; padding: 12px 0 8px; font-size: var(--text-base); }
  section { min-width: 0; padding: 0 16px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  h2 ~ :global(.setting), section :global(details .setting) { border-top: 1px solid var(--border); }
</style>
