<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One setting for long chats: a chat's, or without `chat` the one for all
     chats. Shows the value in use and saves its one key. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import Switch from '../ui/Switch.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { Connection } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { isChanged, ROWS, toStore, typedCount, type CountKey, type LongChatKey, type LongChats } from '../../lib/settings/longChats';

  let { setting, now, connections, chat }: { setting: LongChatKey; now: LongChats; connections: Connection[]; chat?: ChatState } = $props();

  const row = $derived(ROWS[setting]);
  const control = $derived(row.control);
  const name = $derived(row.name());
  const value = $derived(now[setting]);

  const own = $derived.by(() => {
    const drop = () => store(null);
    if (!chat) return isChanged(setting, app.userSettings) ? { note: t('settings.row.changed'), action: t('settings.row.reset'), label: t('settings.row.resetNamed', { name }), drop } : null;
    return setting in chat.settings ? { note: t('summary.own'), action: t('summary.useAll'), label: t('summary.useAllNamed', { setting: name }), drop } : null;
  });

  const entry = () => (chat ? chat.settings : app.userSettings)[setting];
  const revision = () => entry()?.rev ?? 0;

  /** Saves from the revision `base`. The revision it is at now, or null when it was not saved. */
  async function send(raw: unknown, base: number): Promise<number | null> {
    if (!chat) return (await app.setUserSetting(setting, raw, base)) ? revision() : null;
    try {
      await chat.setSetting(setting, raw, base);
      return revision();
    } catch (e) {
      app.toast(errText(e), 'error');
      return null;
    }
  }

  let last: Promise<number | null> = Promise.resolve(null);
  let waiting = 0;

  /**
   * One save at a time: a click on Reset first saves what was typed, and then
   * starts from that save. When that one failed, it starts from what the
   * person saw, so a change made elsewhere is still a conflict.
   */
  async function store(raw: unknown): Promise<void> {
    const seen = revision();
    const before = waiting ? last : null;
    waiting++;
    last = (async () => {
      const mine = await before;
      return send(raw, mine ?? seen);
    })();
    try {
      await last;
    } finally {
      waiting--;
    }
  }

  const save = (v: LongChats[LongChatKey]) => store(toStore(setting, v, !!chat));

  const canBeOff = $derived(control.kind === 'count' && !!control.off);
  /** What the number's box holds: nothing when it is off, so that "Off" shows in it. */
  const boxed = () => (canBeOff && value === 0 ? '' : String(value));

  // After a save each control shows the value in use. It may be the one from
  // before, which redraws nothing. Anything typed meanwhile stays.
  async function saveSwitch(el: HTMLInputElement) {
    const sent = el.checked;
    await save(sent);
    if (el.checked === sent) el.checked = value as boolean;
  }

  async function saveCount(el: HTMLInputElement) {
    const sent = el.value;
    // Something that is no number reads as an empty box, and must not count as one.
    if (!el.validity.badInput) {
      // How many messages always go is empty in a chat that follows all chats.
      if (chat && setting === 'history_keep_newest' && !sent) await store(null);
      else await save(typedCount(setting as CountKey, sent));
    }
    if (el.value === sent) el.value = boxed();
  }

  /** A lone "-" reads as an empty box, so leaving it is no change and "" would not clear it. */
  function tidy(el: HTMLInputElement) {
    if (!el.validity.badInput) return;
    el.value = '0';
    el.value = boxed();
  }

  async function saveText(el: HTMLInputElement | HTMLTextAreaElement) {
    const sent = el.value;
    await save(sent.trim() ? sent : '');
    if (el.value === sent) el.value = value as string;
  }
</script>

<SettingRow
  {setting}
  {name}
  help={row.help?.()}
  unit={control.kind === 'count' ? control.unit?.() : undefined}
  wide={control.kind === 'text' || control.kind === 'line'}
  named={control.kind === 'connection' || control.kind === 'place'}
  {own}
>
  {#snippet field({ id, describedby })}
    {#if control.kind === 'switch'}
      <Switch {id} checked={value as boolean} {describedby} onchange={(el) => void saveSwitch(el)} />
    {:else if control.kind === 'count'}
      <input
        {id}
        type="number"
        inputmode="numeric"
        min={control.min}
        max={control.max}
        value={boxed()}
        placeholder={canBeOff ? t('settings.row.off') : undefined}
        aria-valuetext={canBeOff && value === 0 ? t('settings.row.off') : undefined}
        aria-describedby={describedby}
        onchange={(e) => void saveCount(e.currentTarget)}
        onblur={(e) => tidy(e.currentTarget)}
      />
    {:else if control.kind === 'text'}
      <textarea {id} rows="4" value={value as string} aria-describedby={describedby} onchange={(e) => void saveText(e.currentTarget)}></textarea>
    {:else if control.kind === 'line'}
      <input {id} type="text" value={value as string} aria-describedby={describedby} onchange={(e) => void saveText(e.currentTarget)} />
    {:else if control.kind === 'place'}
      <Select
        value={value as string}
        label={name}
        {describedby}
        options={[
          { value: 'before_history', label: t('summary.beforeHistory') },
          { value: 'depth', label: t('summary.atDepth') },
        ]}
        onchange={(v) => void save(v === 'depth' ? 'depth' : 'before_history')}
      />
    {:else}
      <Select
        value={value === null ? '' : String(value)}
        label={name}
        {describedby}
        options={[{ value: '', label: chat ? t('summary.sameConnection') : t('summary.sameConnectionAll') }, ...connections.map((c) => ({ value: String(c.id), label: c.name }))]}
        onchange={(v) => void save(v === '' ? null : Number(v))}
      />
    {/if}
  {/snippet}
</SettingRow>

<style>
  input[type='number'] { width: 7em; }
  /* "Off" is the value here, not a hint. */
  input::placeholder { color: var(--text); opacity: 1; }
  input[type='text'], textarea { width: 100%; }
  textarea { resize: vertical; }
</style>
