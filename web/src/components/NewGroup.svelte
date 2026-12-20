<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../lib/app.svelte';
  import { http, newOpId } from '../lib/api/http';
  import type { CreateGroup, Created } from '../lib/api/types';
  import { listCharacters, type CharacterPick } from '../lib/chat/characters';

  let { onclose, oncreated }: { onclose: () => void; oncreated: (id: number) => void } = $props();

  let characters = $state<CharacterPick[]>([]);
  let picked = $state<number[]>([]);
  let title = $state('');
  let busy = $state(false);
  let loaded = $state(false);

  onMount(async () => {
    characters = await listCharacters();
    loaded = true;
  });

  function toggle(id: number, on: boolean) {
    picked = on ? [...picked, id] : picked.filter((x) => x !== id);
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

<div class="modal" role="dialog" aria-modal="true" aria-labelledby="ng-title">
  <div class="dialog">
    <h2 id="ng-title">New group chat</h2>
    <input placeholder="Title (optional)" bind:value={title} aria-label="Group title" />
    <p class="muted small">Pick two or more characters. The order you pick them is their turn order.</p>
    <div class="list">
      {#each characters as c (c.id)}
        <label><input type="checkbox" checked={picked.includes(c.id)} onchange={(e) => toggle(c.id, e.currentTarget.checked)} /> {c.name}</label>
      {:else}
        <p class="muted">{loaded ? 'No characters found yet. Open a chat with each character first.' : 'Loading characters…'}</p>
      {/each}
    </div>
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
  .list { display: grid; gap: 4px; max-height: 50vh; overflow-y: auto; }
  .list label { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  .row { display: flex; gap: 8px; justify-content: flex-end; }
</style>
