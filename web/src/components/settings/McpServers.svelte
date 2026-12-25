<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- MCP servers (EXT-04) and the permission of each of their tools. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { McpServer, Tool, ToolPermission, TrashTarget, UpdateMcpServer } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import Select from '../ui/Select.svelte';
  import McpServerDialog from './McpServerDialog.svelte';
  import ToolList from './ToolList.svelte';

  interface Props {
    tools: Tool[];
    options: { value: ToolPermission; label: string }[];
    /** Reads the tools again. */
    reload: () => Promise<void>;
  }
  let { tools, options, reload }: Props = $props();

  let servers = $state<McpServer[]>([]);
  let error = $state('');
  /** The server in the dialog; `null` for a new one. */
  let editing = $state<McpServer | null | undefined>(undefined);
  let checking = $state<number | null>(null);

  async function load() {
    try {
      servers = await http.get<McpServer[]>('/api/mcp/servers');
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(() => {
    void load();
    return app.onAnyEvent((e) => {
      const trashed = e.kind === 'trash' && (e.payload as { kind?: string }).kind === 'mcp_server';
      if (e.kind !== 'mcp_server' && !trashed) return;
      void load();
      void reload();
    });
  });

  async function act(work: () => Promise<unknown>) {
    try {
      await work();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
    await Promise.all([load(), reload()]);
  }

  const setEnabled = (s: McpServer, enabled: boolean) =>
    act(() => http.post(`/api/mcp/servers/${s.id}/update`, { op_id: newOpId(), base_rev: s.rev, enabled } satisfies UpdateMcpServer));

  async function check(s: McpServer) {
    checking = s.id;
    await act(async () => {
      const now = await http.post<McpServer>(`/api/mcp/servers/${s.id}/check`, { op_id: newOpId() });
      app.toast(t('settings.mcp.checked', { name: now.name, count: now.tools }));
    });
    checking = null;
  }

  const remove = (s: McpServer) =>
    act(async () => {
      const body: TrashTarget = { op_id: newOpId(), kind: 'mcp_server', id: s.id, base_rev: s.rev };
      await http.post('/api/trash/delete', body);
      app.toast(t('settings.mcp.removed', { name: s.name }));
    });

  const toolsOf = (s: McpServer) => tools.filter((x) => x.server === s.id);

  async function setAll(s: McpServer, value: string) {
    for (const tool of toolsOf(s)) {
      if (!await app.setUserSetting(`tool.${tool.name}`, value)) return;
    }
  }

  function saved(s: McpServer) {
    if (editing === null) app.toast(t('settings.mcp.added', { name: s.name, count: s.tools }));
    editing = undefined;
    void load();
    void reload();
  }
</script>

<section data-setting="mcp">
  <h2>{t('settings.mcp.title')}</h2>
  <p class="muted">{t('settings.mcp.intro')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <ul>
    {#each servers as s (s.id)}
      {const own = $derived(toolsOf(s))}
      <li>
        <div class="head">
          <label class="name">
            <input type="checkbox" checked={s.enabled} aria-label={t('settings.mcp.on', { name: s.name })} onchange={(e) => void setEnabled(s, e.currentTarget.checked)} />
            <b>{s.name}</b>
          </label>
          <span class="muted small">{t('settings.mcp.tools', { count: s.tools })}</span>
        </div>
        <code class="small">{s.url ?? [s.command, ...s.args].join(' ')}</code>
        <div class="row">
          <button disabled={checking !== null} onclick={() => void check(s)}>{checking === s.id ? t('settings.mcp.checking') : t('settings.mcp.checkAgain')}</button>
          <button onclick={() => (editing = s)}>{t('common.action.edit')}</button>
          <button class="danger" onclick={() => void remove(s)}>{t('common.action.delete')}</button>
        </div>
        {#if own.length}
          <details>
            <summary>{t('settings.mcp.show', { name: s.name })}</summary>
            {#if own.length > 1}
              <div class="all">
                <Select value="" options={[{ value: '', label: t('settings.mcp.allChoose'), disabled: true }, ...options]} label={t('settings.mcp.allTools', { name: s.name })} onchange={(v) => void setAll(s, v)} />
              </div>
            {/if}
            <ToolList tools={own} {options} />
          </details>
        {/if}
      </li>
    {:else}
      <li class="muted">{t('settings.mcp.empty')}</li>
    {/each}
  </ul>
  <div><button class="primary" onclick={() => (editing = null)}>{t('settings.mcp.add')}</button></div>
</section>

{#if editing !== undefined}
  <McpServerDialog server={editing} onsaved={saved} onclose={() => (editing = undefined)} />
{/if}

<style>
  section { display: grid; gap: 12px; }
  h2 { margin: 12px 0 0; font-size: var(--text-2xl); }
  p { margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  li { display: grid; gap: 6px; background: var(--panel); border-radius: var(--radius-md); padding: 10px; min-width: 0; }
  .head { display: flex; gap: 8px; align-items: center; justify-content: space-between; }
  .name { display: flex; gap: 8px; align-items: center; min-width: 0; overflow-wrap: anywhere; }
  .small { font-size: var(--text-sm); }
  code { overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  summary { cursor: pointer; padding: 6px 0; }
  .all { display: flex; justify-content: flex-end; margin-bottom: 12px; }
</style>
