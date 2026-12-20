<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { closable } from '../lib/ui/back.svelte';
  import { app, errText } from '../lib/app.svelte';
  import { http, newOpId } from '../lib/api/http';
  import type { CreateGroup, Created } from '../lib/api/types';
  import type { CharacterPick } from '../lib/chat/characters';
  import CharacterPicker from './CharacterPicker.svelte';

  let { onclose, oncreated }: { onclose: () => void; oncreated: (id: number) => void } = $props();

  let picked = $state<number[]>([]);
  let title = $state('');
  let busy = $state(false);

  let names = $state<Record<number, string>>({});

  function toggle(c: CharacterPick, on: boolean) {
    picked = on ? [...picked, c.id] : picked.filter((x) => x !== c.id);
    names[c.id] = c.name;
  }

  async function create() {
    busy = true;
    const body: CreateGroup = { op_id: newOpId(), character_ids: picked };
    if (title.trim()) body.title = title.trim();
    try {
      const c = await http.post<Created>('/api/chats/group', body);
      await app.loadChats();
      oncreated(c.chat_id);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }
</script>

<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="ng-title">
  <div class="dialog">
    <h2 id="ng-title">New group chat</h2>
    <input placeholder="Title (optional)" bind:value={title} aria-label="Group title" />
    <p class="muted small">Pick two or more characters. The order you pick them is their turn order.</p>
    <CharacterPicker multiple selected={picked} onpick={toggle} />
    {#if picked.length}<p class="small">Turn order: {picked.map((id) => names[id]).join(', ')}</p>{/if}
    <div class="row">
      <button onclick={onclose}>Cancel</button>
      <button class="primary" disabled={busy || picked.length < 2} onclick={create}>Start group</button>
    </div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; }
  h2 { margin: 0; font-size: 18px; }
  .small { font-size: 12px; margin: 0; }
  .row { display: flex; gap: 8px; justify-content: flex-end; }
</style>
