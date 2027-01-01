<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TrashItem, TrashKind, TrashTarget } from '../../lib/api/types';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  const KIND = {
    chat: 'admin.trash.kind.chat',
    group: 'admin.trash.kind.group',
    character: 'admin.trash.kind.character',
    tag: 'admin.trash.kind.tag',
    lorebook: 'admin.trash.kind.lorebook',
    lore_entry: 'admin.trash.kind.loreEntry',
    persona: 'admin.trash.kind.persona',
    preset: 'admin.trash.kind.preset',
    connection: 'admin.trash.kind.connection',
    extension_data: 'admin.trash.kind.extensionData',
    chat_folder: 'admin.trash.kind.chatFolder',
    chat_collection: 'admin.trash.kind.chatCollection',
    character_collection: 'admin.trash.kind.characterCollection',
    mcp_server: 'admin.trash.kind.mcpServer',
    skill: 'admin.trash.kind.skill',
    memory_book: 'admin.trash.kind.memoryBook',
    memory: 'admin.trash.kind.memory',
    tracker: 'admin.trash.kind.tracker',
  } as const satisfies Record<TrashKind, string>;

  let items = $state<TrashItem[]>([]);
  let loading = $state(true);
  let error = $state('');

  async function load() {
    loading = true;
    try {
      items = await http.get<TrashItem[]>('/api/trash');
      error = '';
    } catch (e) {
      error = errText(e);
    } finally {
      loading = false;
    }
  }

  onMount(load);

  async function act(it: TrashItem, action: 'restore' | 'purge') {
    if (action === 'purge' && !await askConfirm(t('admin.trash.confirmPurge', { name: it.name }))) return;
    const body: TrashTarget = { op_id: newOpId(), kind: it.kind, id: it.id };
    try {
      const r = await http.post<{ purged?: boolean; partly?: boolean }>(`/api/trash/${action}`, body);
      if (action === 'purge' && r.purged === false) app.toast(t(r.partly ? 'admin.trash.keptPart' : 'admin.trash.kept'), 'info');
      await load();
      if (it.kind.startsWith('chat')) void app.loadChats();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }
</script>

<div class="trash">
  <h1>{t('admin.trash.title')}</h1>
  <p class="muted">
    {t('admin.trash.about')}
    <button class="icon" onclick={(e) => app.openSettingsPage('cleanup', e)}>{t('admin.trash.cleanup')}</button>
  </p>
  {#if error}<p class="error">{error}</p>{/if}
  {#if loading}
    <p class="muted">{t('common.state.loading')}</p>
  {:else if items.length === 0}
    <p class="muted">{t('admin.trash.empty')}</p>
  {:else}
    <ul>
      {#each items as it (`${it.kind}:${it.id}`)}
        <li>
          <span class="kind">{t(KIND[it.kind])}</span>
          <span class="name">{it.name}</span>
          <span class="muted when">{fmt.dateTime(it.deleted_at * 1000)}</span>
          <button onclick={() => act(it, 'restore')}>{t('admin.trash.restore')}</button>
          <button class="danger" onclick={() => act(it, 'purge')}>{t('admin.trash.purge')}</button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .trash { padding: 16px; max-width: 760px; }
  h1 { margin: 0 0 4px; font-size: var(--text-4xl); }
  ul { list-style: none; padding: 0; display: grid; gap: 6px; }
  li { display: grid; grid-template-columns: auto 1fr auto auto; gap: 4px 10px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 8px 10px; }
  .kind { font-size: var(--text-xs); text-transform: uppercase; color: var(--muted); }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .when { grid-column: 2; font-size: var(--text-sm); }
  @media (max-width: 520px) { li { grid-template-columns: 1fr auto; } .kind, .when { grid-column: 1 / -1; } }
</style>
