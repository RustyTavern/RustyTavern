<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Who is in a chat and how they take turns (GRP-01 to GRP-04). Adding a
     character to a solo chat turns it into a group and keeps the history. -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { modal } from '../../lib/ui/modal.svelte';
  import { onDestroy, onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { GroupGreeting, Member, MemberHistory } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import type { CharacterPick } from '../../lib/chat/characters';
  import { t } from '../../lib/i18n/index.svelte';
  import CharacterPicker from '../CharacterPicker.svelte';
  import Select from '../ui/Select.svelte';
  import GroupGreetingEditor from './GroupGreetingEditor.svelte';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();

  const ORDERS = [
    { value: 'natural', label: 'chat.members.order.natural', hint: 'chat.members.order.naturalHint' },
    { value: 'list', label: 'chat.members.order.list', hint: 'chat.members.order.listHint' },
    { value: 'random', label: 'chat.members.order.random', hint: 'chat.members.order.randomHint' },
    { value: 'manual', label: 'chat.members.order.manual', hint: 'chat.members.order.manualHint' },
  ] as const;
  const orderHint = $derived(ORDERS.find((o) => o.value === order)?.hint);
  const HISTORIES = [
    { value: 'all', label: 'chat.members.history.all' },
    { value: 'present', label: 'chat.members.history.present' },
    { value: 'summary', label: 'chat.members.history.summary' },
  ] as const satisfies readonly { value: MemberHistory; label: string }[];

  let adding = $state(false);
  let busy = $state(false);
  // What was typed and not saved yet, with the revision it started from. While
  // it is null the box follows the saved text, also when another device changes it.
  let scenarioDraft = $state<{ text: string; rev: number } | null>(null);
  let greetingDraft = $state<GroupGreeting | null>(null);

  const members = $derived(chat.activeMembers);
  const order = $derived((chat.settings['turn_order']?.value as string | undefined) ?? 'natural');

  const savedScenario = $derived((chat.settings['group_scenario']?.value as string | undefined) ?? '');
  const greeting = $derived(greetingDraft ?? chat.greeting);
  const greetingReady = $derived(greeting.mode !== 'written' || greeting.texts.some((x) => x.trim()));

  onMount(() => void chat.loadSettings());
  // Closing with Esc takes the box away before it loses focus.
  onDestroy(saveScenario);

  async function run(fn: () => Promise<void>) {
    busy = true;
    try {
      await fn();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function move(m: Member, dir: -1 | 1) {
    const i = members.indexOf(m);
    const other = members[i + dir];
    if (!other) return;
    void run(async () => {
      await chat.member('update', m.character_id, { position: other.position });
      await chat.member('update', other.character_id, { position: m.position });
    });
  }

  async function remove(m: Member) {
    if (!await askConfirm(t('chat.members.removeConfirm', { name: m.name }))) return;
    void run(() => chat.member('remove', m.character_id));
  }

  function add(c: CharacterPick) {
    adding = false;
    void run(() => chat.member('add', c.id));
  }

  function typeScenario(text: string) {
    scenarioDraft = { text, rev: scenarioDraft?.rev ?? chat.settings['group_scenario']?.rev ?? 0 };
  }

  let savingScenario = false;
  function saveScenario() {
    const draft = scenarioDraft;
    if (!draft || savingScenario) return;
    const v = draft.text.trim();
    if (v === savedScenario) {
      scenarioDraft = null;
      return;
    }
    savingScenario = true;
    void run(async () => {
      try {
        await chat.setSetting('group_scenario', v ? v : null, draft.rev);
        if (scenarioDraft?.text === draft.text) scenarioDraft = null;
        else if (scenarioDraft) scenarioDraft.rev = chat.settings['group_scenario']?.rev ?? 0;
      } catch (e) {
        // Changed elsewhere: keep what was typed, so saving again is a choice.
        if (scenarioDraft) scenarioDraft.rev = chat.settings['group_scenario']?.rev ?? 0;
        throw e;
      } finally {
        savingScenario = false;
      }
    });
  }

  function saveGreeting() {
    void run(async () => {
      await chat.setGreeting(greeting);
      greetingDraft = null;
    });
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="mp-title">
  <div class="dialog">
    <header>
      <h2 id="mp-title">{chat.kind === 'group' ? t('chat.members.title') : t('chat.members.titleSolo')}</h2>
      <button class="icon" aria-label={t('common.action.close')} onclick={onclose}>✕</button>
    </header>

    <ul>
      {#each members as m, i (m.character_id)}
        <li class={{ muted: m.muted }}>
          <div class="top">
            <b>{m.name}</b>
            {#if m.muted}<span class="tag">{t('chat.members.muted')}</span>{/if}
            <span class="spacer"></span>
            {#if members.length > 1}
              <button class="icon" aria-label={t('chat.members.moveUp', { name: m.name })} disabled={busy || i === 0} onclick={() => move(m, -1)}>↑</button>
              <button class="icon" aria-label={t('chat.members.moveDown', { name: m.name })} disabled={busy || i === members.length - 1} onclick={() => move(m, 1)}>↓</button>
              <button class="danger" disabled={busy} onclick={() => remove(m)}>{t('chat.members.remove')}</button>
            {/if}
          </div>
          {#if m.card_version_id === null}
            <p class="ver muted">{t('chat.members.followsNewest')} <button class="link" disabled={busy || m.current_version_id === null} onclick={() => run(() => chat.pin(m.character_id, m.current_version_id))}>{t('chat.members.keepVersion')}</button></p>
          {:else if m.current_version_id !== null && m.current_version_id !== m.card_version_id}
            <p class="ver newer">
              {t('chat.members.newer', { name: m.name })}
              <button class="link" disabled={busy} onclick={() => run(() => chat.pin(m.character_id, m.current_version_id))}>{t('chat.members.useIt')}</button>
              <button class="link" disabled={busy} onclick={() => run(() => chat.pin(m.character_id, null))}>{t('chat.members.alwaysNewest')}</button>
            </p>
          {/if}
          {#if members.length > 1}
            <div class="opts">
              <label><input type="checkbox" checked={m.muted} disabled={busy} onchange={(e) => run(() => chat.member('update', m.character_id, { muted: e.currentTarget.checked }))} /> {t('chat.members.mute')}</label>
              <label title={t('chat.members.includeCardHint')}><input type="checkbox" checked={m.include_card} disabled={busy} onchange={(e) => run(() => chat.member('update', m.character_id, { include_card: e.currentTarget.checked }))} /> {t('chat.members.includeCard')}</label>
              <label class="weight">
                {t('chat.members.talks')}
                <input type="number" min="0" max="100" step="1" value={m.talk_weight} disabled={busy} aria-label={t('chat.members.talkLabel', { name: m.name })}
                  onchange={(e) => {
                    const v = Number(e.currentTarget.value);
                    if (Number.isFinite(v) && v >= 0 && v <= 100) void run(() => chat.member('update', m.character_id, { talk_weight: v }));
                  }} />
              </label>
              {#if chat.kind === 'group'}
                <span class="knows" title={t('chat.members.knowsHint')}>
                  {t('chat.members.knows')}
                  <Select value={m.history} disabled={busy} label={t('chat.members.knowsLabel', { name: m.name })} testid="knows-{m.character_id}"
                    options={HISTORIES.map((h) => ({ value: h.value, label: t(h.label) }))}
                    onchange={(v) => run(() => chat.member('update', m.character_id, { history: v as MemberHistory }))} />
                </span>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ul>

    {#if adding}
      <div class="pick">
        <CharacterPicker exclude={members.map((m) => m.character_id)} onpick={(c) => add(c)} />
        <button class="icon" onclick={() => (adding = false)}>{t('common.action.cancel')}</button>
      </div>
    {:else}
      <button disabled={busy} onclick={() => (adding = true)}>{t('chat.members.add')}</button>
      {#if chat.kind === 'solo'}<p class="muted small">{t('chat.members.addHint')}</p>{/if}
    {/if}

    {#if chat.kind === 'group'}
      <section>
        <h3>{t('chat.members.whoNext')}</h3>
        <div class="orders" role="radiogroup" aria-label={t('chat.members.turnOrder')}>
          {#each ORDERS as o (o.value)}
            <label title={t(o.hint)}><input type="radio" name="turn-{chat.id}" checked={order === o.value} onchange={() => run(() => chat.setSetting('turn_order', o.value))} /> {t(o.label)}</label>
          {/each}
        </div>
        <p class="muted small">{orderHint ? t(orderHint) : ''}</p>
      </section>
      {#if chat.onlyGreetings || greetingDraft}
        <section class="opening">
          <h3>{t('chat.greeting.title')}</h3>
          <GroupGreetingEditor value={greeting} members={members.map((m) => ({ id: m.character_id, name: m.name }))} disabled={busy} onchange={(g) => (greetingDraft = g)} />
          {#if greetingDraft}
            <p class="muted small">{t('chat.greeting.useHint')}</p>
            <button disabled={busy || !greetingReady} onclick={saveGreeting}>{t('chat.greeting.use')}</button>
          {/if}
        </section>
      {/if}
      <section>
        <h3>{t('chat.members.scenario')}</h3>
        <p class="muted small">{t('chat.members.scenarioHint')}</p>
        <ExpandBox label={t('chat.members.scenario')}><textarea value={scenarioDraft?.text ?? savedScenario} oninput={(e) => typeScenario(e.currentTarget.value)} onblur={saveScenario} rows="3" placeholder={t('chat.members.scenarioPlaceholder')}></textarea></ExpandBox>
      </section>
    {/if}
  </div>
</div>

<style>
  .ver { margin: 2px 0 0; font-size: var(--text-sm); }
  .ver.newer { color: var(--accent); }
  .link { background: none; border: none; color: var(--accent); padding: 0 4px; font-size: var(--text-sm); cursor: pointer; text-decoration: underline; }
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; align-content: start; }
  header { display: flex; align-items: center; }
  header h2 { margin: 0; font-size: var(--text-2xl); flex: 1; }
  h3 { margin: 0 0 4px; font-size: var(--text-lg); }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }
  li { background: var(--bg-2); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 6px; }
  li.muted b { opacity: 0.6; }
  .pick { display: grid; gap: 6px; }
  .top, .opts, .orders { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .spacer { flex: 1; }
  .opts { font-size: var(--text-md); }
  .opts label, .orders label, .knows { display: flex; gap: 4px; align-items: center; }
  .weight input { width: 64px; }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--bg); }
  .small { font-size: var(--text-sm); margin: 0; }
  .opening { display: grid; gap: 6px; justify-items: start; }
  textarea { width: 100%; resize: vertical; }
</style>
