<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One setting of the picked place that is picked from a list. Without a
     value of its own it says what is used. -->
<script lang="ts">
  import Select, { type SelectOption } from '../ui/Select.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import type { Picked } from '../../lib/settings/picked.svelte';
  import { SaveTurn } from '../../lib/settings/saveTurn';

  interface Props {
    picked: Picked;
    setting: string;
    name: string;
    help?: string;
    /** What is used without a value here. */
    same: string;
    options: SelectOption[];
    /** Names a stored value that is not in the list any more. */
    gone?: (value: string) => string;
    disabled?: boolean;
    /** What is saved for an option. */
    store?: (value: string) => unknown;
  }
  // Made anew for each place, so `settings` stays the one it was made for.
  let { picked, setting, name, help, same, options, gone, disabled = false, store = (v) => v }: Props = $props();
  // svelte-ignore state_referenced_locally
  const { settings } = picked;

  const value = $derived(String(settings.entries[setting]?.value ?? ''));
  const lost = $derived(gone !== undefined && value !== '' && !options.some((o) => o.value === value));

  const turn = new SaveTurn(
    () => settings.entries[setting]?.rev ?? 0,
    async (raw, base) => {
      const revs = await settings.save({ [setting]: raw }, { [setting]: base });
      if (!Array.isArray(revs)) return revs;
      return raw === null ? 0 : (revs[0] ?? 0);
    },
  );

  const own = $derived(
    value === '' ? null : { note: t('settings.row.setHere'), action: t('settings.row.reset'), label: t('settings.row.resetNamed', { name }), drop: () => turn.save(null) },
  );
</script>

<SettingRow {setting} {name} {help} {own} named>
  {#snippet field({ describedby })}
    <Select
      {value}
      label={name}
      {describedby}
      {disabled}
      options={[{ value: '', label: t('settings.row.same', { value: same }) }, ...options, ...(lost && gone ? [{ value, label: gone(value) }] : [])]}
      onchange={(v) => void turn.save(v === '' ? null : store(v))}
    />
  {/snippet}
</SettingRow>
