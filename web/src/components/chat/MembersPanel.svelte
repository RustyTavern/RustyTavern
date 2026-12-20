<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Who is in a chat and how they take turns (GRP-01 to GRP-04). Adding a
     character to a solo chat turns it into a group and keeps the history. -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { Member } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import type { CharacterPick } from '../../lib/chat/characters';
  import CharacterPicker from '../CharacterPicker.svelte';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();

  const ORDERS = [
    { value: 'natural', label: 'Natural', hint: 'Whoever the last message names, otherwise a weighted pick' },
    { value: 'list', label: 'In order', hint: 'Members take turns from the top of the list' },
    { value: 'random', label: 'Random', hint: 'Anyone, weighted by talk frequency' },
    { value: 'manual', label: 'I pick', hint: 'You choose who speaks each time' },
  ];

  let adding = $state(false);
  let busy = $state(false);
  let scenario = $state('');

  const members = $derived(chat.activeMembers);
  const order = $derived((chat.settings['turn_order']?.value as string | undefined) ?? 'natural');

  onMount(async () => {
    await chat.loadSettings();
    scenario = (chat.settings['group_scenario']?.value as string | undefined) ?? '';
  });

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

  function remove(m: Member) {
    if (!confirm(`Remove ${m.name} from this chat? Their messages stay.`)) return;
    void run(() => chat.member('remove', m.character_id));
  }

  function add(c: CharacterPick) {
    adding = false;
    void run(() => chat.member('add', c.id));
  }

  function saveScenario() {
    const v = scenario.trim();
    const cur = (chat.settings['group_scenario']?.value as string | undefined) ?? '';
    if (v === cur) return;
    void run(() => chat.setSetting('group_scenario', v ? v : null));
  }
</script>

<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="mp-title">
  <div class="dialog">
    <header>
      <h2 id="mp-title">{chat.kind === 'group' ? 'Members' : 'Characters in this chat'}</h2>
      <button class="icon" aria-label="Close" onclick={onclose}>✕</button>
    </header>

    <ul>
      {#each members as m, i (m.character_id)}
        <li class={{ muted: m.muted }}>
          <div class="top">
            <b>{m.name}</b>
            {#if m.muted}<span class="tag">muted</span>{/if}
            <span class="spacer"></span>
            {#if members.length > 1}
              <button class="icon" aria-label="Move {m.name} up" disabled={busy || i === 0} onclick={() => move(m, -1)}>↑</button>
              <button class="icon" aria-label="Move {m.name} down" disabled={busy || i === members.length - 1} onclick={() => move(m, 1)}>↓</button>
              <button class="danger" disabled={busy} onclick={() => remove(m)}>Remove</button>
            {/if}
          </div>
          {#if m.card_version_id === null}
            <p class="ver muted">Follows the newest card. <button class="link" disabled={busy || m.current_version_id === null} onclick={() => run(() => chat.pin(m.character_id, m.current_version_id))}>Keep this version</button></p>
          {:else if m.current_version_id !== null && m.current_version_id !== m.card_version_id}
            <p class="ver newer">
              A newer version of {m.name}'s card is available.
              <button class="link" disabled={busy} onclick={() => run(() => chat.pin(m.character_id, m.current_version_id))}>Use it here</button>
              <button class="link" disabled={busy} onclick={() => run(() => chat.pin(m.character_id, null))}>Always use the newest</button>
            </p>
          {/if}
          {#if members.length > 1}
            <div class="opts">
              <label><input type="checkbox" checked={m.muted} disabled={busy} onchange={(e) => run(() => chat.member('update', m.character_id, { muted: e.currentTarget.checked }))} /> Muted</label>
              <label title="Their card stays in the prompt when someone else is speaking"><input type="checkbox" checked={m.include_card} disabled={busy} onchange={(e) => run(() => chat.member('update', m.character_id, { include_card: e.currentTarget.checked }))} /> Card always in prompt</label>
              <label class="weight">
                Talks
                <input type="number" min="0" max="100" step="1" value={m.talk_weight} disabled={busy} aria-label="Talk frequency for {m.name}"
                  onchange={(e) => {
                    const v = Number(e.currentTarget.value);
                    if (Number.isFinite(v) && v >= 0 && v <= 100) void run(() => chat.member('update', m.character_id, { talk_weight: v }));
                  }} />
              </label>
            </div>
          {/if}
        </li>
      {/each}
    </ul>

    {#if adding}
      <div class="pick">
        <CharacterPicker exclude={members.map((m) => m.character_id)} onpick={(c) => add(c)} />
        <button class="icon" onclick={() => (adding = false)}>Cancel</button>
      </div>
    {:else}
      <button disabled={busy} onclick={() => (adding = true)}>Add a character…</button>
      {#if chat.kind === 'solo'}<p class="muted small">Adding someone turns this into a group chat. The history stays.</p>{/if}
    {/if}

    {#if chat.kind === 'group'}
      <section>
        <h3>Who speaks next</h3>
        <div class="orders" role="radiogroup" aria-label="Turn order">
          {#each ORDERS as o (o.value)}
            <label title={o.hint}><input type="radio" name="turn-{chat.id}" checked={order === o.value} onchange={() => run(() => chat.setSetting('turn_order', o.value))} /> {o.label}</label>
          {/each}
        </div>
        <p class="muted small">{ORDERS.find((o) => o.value === order)?.hint}</p>
      </section>
      <section>
        <h3>Scenario for the whole group</h3>
        <textarea bind:value={scenario} onblur={saveScenario} rows="3" placeholder="Leave empty to use each character's own scenario"></textarea>
      </section>
    {/if}
  </div>
</div>

<style>
  .ver { margin: 2px 0 0; font-size: 12px; }
  .ver.newer { color: var(--accent); }
  .link { background: none; border: none; color: var(--accent); padding: 0 4px; font-size: 12px; cursor: pointer; text-decoration: underline; }
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; align-content: start; }
  header { display: flex; align-items: center; }
  header h2 { margin: 0; font-size: 18px; flex: 1; }
  h3 { margin: 0 0 4px; font-size: 14px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }
  li { background: var(--bg-2); border-radius: 8px; padding: 8px 10px; display: grid; gap: 6px; }
  li.muted b { opacity: 0.6; }
  .pick { display: grid; gap: 6px; }
  .top, .opts, .orders { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .spacer { flex: 1; }
  .opts { font-size: 13px; }
  .opts label, .orders label { display: flex; gap: 4px; align-items: center; }
  .weight input { width: 64px; }
  .tag { font-size: 11px; padding: 1px 6px; border-radius: 6px; background: var(--bg); }
  .small { font-size: 12px; margin: 0; }
  textarea { width: 100%; resize: vertical; }
</style>
