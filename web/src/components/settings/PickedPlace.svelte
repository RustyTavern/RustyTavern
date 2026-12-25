<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- "Change these for": all chats, a connection or a preset. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import { app } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import type { Picked } from '../../lib/settings/picked.svelte';

  let { picked, setting }: { picked: Picked; setting: string } = $props();

  const active = $derived(app.userSettings['preset']?.value);
  const options = $derived([
    { value: 'user', label: t('settings.place.all') },
    ...picked.connections.map((c) => ({ value: `connection:${c.id}`, label: c.name, group: t('settings.place.connections') })),
    ...picked.presets.map((p) => ({ value: `preset:${p.id}`, label: p.id === active ? t('settings.place.inUse', { name: p.name }) : p.name, group: t('settings.place.presets') })),
  ]);
  const about = $derived.by(() => {
    if (picked.place.startsWith('connection:')) return t('settings.place.ofConnection');
    if (picked.place.startsWith('preset:')) return t('settings.place.ofPreset');
    const preset = picked.inUse?.preset;
    return preset ? t('settings.place.ofAllBut', { name: preset.name }) : t('settings.place.ofAll');
  });
</script>

<SettingRow {setting} name={t('settings.place.title')} help={about} named>
  {#snippet field({ describedby })}
    <Select {options} value={picked.place} label={t('settings.place.title')} {describedby} onchange={(v) => void picked.pick(v)} />
  {/snippet}
</SettingRow>
