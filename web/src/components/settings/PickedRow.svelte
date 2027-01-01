<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One reply setting of the picked place. Empty, it shows the value that is
     used; when a closer place sets another one, it says which. -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import Select from '../ui/Select.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import Switch from '../ui/Switch.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { changedValue, typedNumber, UNITS, unsetting, valueSet, type Field } from '../../lib/settings/generationFields';
  import type { Picked } from '../../lib/settings/picked.svelte';
  import { SaveTurn } from '../../lib/settings/saveTurn';

  // Made anew for each place, so `settings` stays the one it was made for.
  let { picked, field: f }: { picked: Picked; field: Field } = $props();
  // svelte-ignore state_referenced_locally
  const { settings } = picked;

  const name = $derived(t(f.name));
  const value = $derived(valueSet(settings.entries, f.key));
  const around = $derived(picked.inUse?.values[f.key]);

  const say = (v: unknown): string => (typeof v === 'boolean' ? (v ? t('settings.row.on') : t('settings.row.off')) : String(v));

  /** What an empty box stands for. */
  const wider = $derived.by(() => {
    if (around?.wider) return say(around.wider.value);
    if (f.key === 'context_length' && picked.inUse?.context_length) return String(picked.inUse.context_length);
    return typeof f.builtIn === 'string' ? t(f.builtIn) : String(f.builtIn ?? '');
  });

  const note = $derived.by(() => {
    const { preset, connection } = picked.inUse ?? {};
    // The profile's own text takes the place of the main entry of the preset it picks.
    const picks = picked.place.startsWith('connection:') && settings.entries['preset']?.value === preset?.id;
    if (f.control === 'text' && preset?.has_order && !picks) return t('settings.generation.ownEntries', { name: preset.name });
    const closer = around?.closer;
    if (!closer) return undefined;
    const by = (closer.from.startsWith('preset:') ? preset?.name : connection?.name) ?? '';
    return f.control === 'text' ? t('settings.generation.ownPrompt', { name: by }) : t('settings.generation.usesInstead', { name: by, value: say(closer.value) });
  });

  const turn = new SaveTurn(
    () => settings.entries[f.key]?.rev ?? 0,
    async (raw, base) => {
      const from = { [f.key]: base };
      const revs = await (raw === null ? settings.rework((entries) => unsetting(entries, f.key), from) : settings.save({ [f.key]: raw }, from));
      if (!Array.isArray(revs)) return revs;
      return raw === null ? 0 : (revs[0] ?? 0);
    },
  );

  const own = $derived(
    (picked.all ? changedValue(settings.entries, f) : value) === null
      ? null
      : {
          note: picked.all ? t('settings.row.changed') : t('settings.row.setHere'),
          action: t('settings.row.reset'),
          label: t('settings.row.resetNamed', { name }),
          drop: () => turn.save(null),
        },
  );

  const boxed = () => (value === null ? '' : String(value));

  // After a save the control shows what is stored. It may be the value from
  // before, which redraws nothing. Anything typed meanwhile stays, and so does
  // what could not be saved.
  async function saveTyped(el: HTMLInputElement | HTMLTextAreaElement) {
    const sent = el.value;
    if (!el.validity.badInput) {
      const saved = await turn.save(f.control === 'number' ? typedNumber(f, sent) : sent.trim() ? sent : null);
      if (saved === null) return;
    }
    if (el.value === sent) el.value = boxed();
  }

  /** A lone "-" reads as an empty box, so leaving it is no change and "" would not clear it. */
  function tidy(el: HTMLInputElement) {
    if (!el.validity.badInput) return;
    el.value = '0';
    el.value = boxed();
  }

  async function saveSwitch(el: HTMLInputElement) {
    const sent = el.checked;
    // Off is the built-in value, which is no entry at all.
    await turn.save(sent || null);
    if (el.checked === sent) el.checked = value === true;
  }
</script>

<SettingRow
  setting={f.key}
  {name}
  help={f.short && t(f.short)}
  about={t(f.help)}
  {note}
  unit={f.unit && t(UNITS[f.unit])}
  wide={f.control === 'text'}
  named={f.control === 'switch' && !picked.all}
  {own}
>
  {#snippet field({ id, describedby })}
    {#if f.control === 'number'}
      <input
        {id}
        type="number"
        inputmode={f.step === 1 && f.min !== undefined ? 'numeric' : undefined}
        min={f.min}
        max={f.max}
        step={f.step}
        value={boxed()}
        placeholder={wider}
        aria-describedby={describedby}
        data-testid="reply-{f.key}"
        onchange={(e) => void saveTyped(e.currentTarget)}
        onblur={(e) => tidy(e.currentTarget)}
      />
    {:else if f.control === 'text'}
      <ExpandBox label={name}>
        <textarea {id} rows="5" value={boxed()} placeholder={wider} aria-describedby={describedby} onchange={(e) => void saveTyped(e.currentTarget)}></textarea>
      </ExpandBox>
    {:else if picked.all}
      <Switch {id} checked={value === true} {describedby} onchange={(el) => void saveSwitch(el)} />
    {:else}
      <Select
        value={value === null ? '' : value ? 'on' : 'off'}
        label={name}
        {describedby}
        options={[
          { value: '', label: t('settings.row.same', { value: around?.wider ? wider : t('settings.row.off') }) },
          { value: 'on', label: t('settings.row.on') },
          { value: 'off', label: t('settings.row.off') },
        ]}
        onchange={(v) => void turn.save(v === '' ? null : v === 'on')}
      />
    {/if}
  {/snippet}
</SettingRow>

<style>
  input { width: 10em; max-width: 100%; }
  textarea { width: 100%; font-family: inherit; resize: vertical; }
</style>
