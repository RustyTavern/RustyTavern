<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Adds or changes an MCP server. The server is contacted before it is
     saved, so a wrong address or key shows here. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { ApproveEndpoint, CreateMcpServer, McpServer, UpdateMcpServer } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { readArgs, readEnv } from '../../lib/mcp';
  import { trapFocus } from '../../lib/ui/focusTrap';
  import { modal } from '../../lib/ui/modal.svelte';

  interface Props {
    server: McpServer | null;
    onsaved: (s: McpServer) => void;
    onclose: () => void;
  }
  let { server, onsaved, onclose }: Props = $props();

  // The dialog is opened anew for each server, so the first value is right.
  // svelte-ignore state_referenced_locally
  const old = server;
  const EXAMPLE = { address: 'https://example.com/mcp', command: 'npx', args: '-y\n@example/server', env: 'API_TOKEN=…' } as const;

  let program = $state(!!old?.command);
  let name = $state(old?.name ?? '');
  let url = $state(old?.url ?? '');
  let key = $state('');
  let removeKey = $state(false);
  let command = $state(old?.command ?? '');
  let args = $state(old?.args.join('\n') ?? '');
  let env = $state('');
  let keep = $state<Record<string, boolean>>(Object.fromEntries((old?.env ?? []).map((n) => [n, true])));
  let busy = $state(false);
  let error = $state('');
  /** An address the server needs approved before it will contact it. */
  let needsApproval = $state<string | null>(null);

  function send(vars: Record<string, string>): Promise<McpServer> {
    if (!old) {
      const body: CreateMcpServer = { op_id: newOpId(), name };
      if (program) Object.assign(body, { command, args: readArgs(args), env: vars });
      else Object.assign(body, { url, ...(key.trim() ? { api_key: key } : {}) });
      return http.post<McpServer>('/api/mcp/servers', body);
    }
    const body: UpdateMcpServer = { op_id: newOpId(), base_rev: old.rev, name };
    if (program) {
      const gone = Object.keys(keep).filter((n) => !keep[n]);
      Object.assign(body, { command, args: readArgs(args), env: { ...Object.fromEntries(gone.map((n) => [n, null])), ...vars } });
    } else {
      body.url = url;
      if (key.trim()) body.api_key = key;
      else if (removeKey) body.api_key = '';
    }
    return http.post<McpServer>(`/api/mcp/servers/${old.id}/update`, body);
  }

  async function save() {
    error = '';
    needsApproval = null;
    const vars = readEnv(env);
    if (typeof vars === 'string') {
      error = t('settings.mcp.envBad', { line: vars });
      return;
    }
    busy = true;
    try {
      onsaved(await send(vars));
    } catch (e) {
      if (e instanceof ApiError && e.code === 'endpoint_not_approved') {
        needsApproval = (e.details as { origin?: string } | undefined)?.origin ?? url;
      }
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  async function approve() {
    if (!needsApproval) return;
    const body: ApproveEndpoint = { op_id: newOpId(), url: needsApproval, all_users: false };
    try {
      await http.post('/api/endpoints/approve', body);
    } catch (e) {
      error = errText(e);
      return;
    }
    await save();
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="mcp-title">
  <form
    class="dialog"
    {@attach trapFocus()}
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <h2 id="mcp-title">{old ? t('settings.mcp.editTitle', { name: old.name }) : t('settings.mcp.addTitle')}</h2>
    {#if !old && app.me?.admin}
      <fieldset>
        <legend class="small muted">{t('settings.mcp.kind')}</legend>
        <label class="check"><input type="radio" name="mcp-kind" checked={!program} onchange={() => (program = false)} />{t('settings.mcp.atAddress')}</label>
        <label class="check"><input type="radio" name="mcp-kind" checked={program} onchange={() => (program = true)} />{t('settings.mcp.asProgram')}</label>
      </fieldset>
    {/if}
    <label class="field">
      <span class="small muted">{t('settings.mcp.name')}</span>
      <input type="text" bind:value={name} required maxlength="100" autocomplete="off" data-autofocus />
    </label>
    {#if program}
      <p class="warn small">{t('settings.mcp.programWarning')}</p>
      <label class="field">
        <span class="small muted">{t('settings.mcp.command')}</span>
        <input type="text" bind:value={command} required placeholder={EXAMPLE.command} autocomplete="off" autocapitalize="off" spellcheck="false" />
      </label>
      <label class="field">
        <span class="small muted">{t('settings.mcp.args')}</span>
        <textarea rows="3" bind:value={args} placeholder={EXAMPLE.args} autocapitalize="off" spellcheck="false"></textarea>
      </label>
      {#if old?.env.length}
        <fieldset>
          <legend class="small muted">{t('settings.mcp.envSet')}</legend>
          {#each old.env as n (n)}
            <label class="check"><input type="checkbox" bind:checked={keep[n]} /><code>{n}</code></label>
          {/each}
        </fieldset>
      {/if}
      <label class="field">
        <span class="small muted">{t('settings.mcp.env')}</span>
        <textarea rows="2" bind:value={env} placeholder={EXAMPLE.env} autocomplete="off" autocapitalize="off" spellcheck="false"></textarea>
      </label>
    {:else}
      <label class="field">
        <span class="small muted">{t('settings.mcp.address')}</span>
        <input type="url" bind:value={url} required placeholder={EXAMPLE.address} />
      </label>
      <label class="field">
        <span class="small muted">{t('settings.mcp.key')}</span>
        <input type="password" bind:value={key} autocomplete="off" />
      </label>
      {#if old?.has_key}
        <p class="small muted">{t('settings.mcp.keySet')}</p>
        <label class="check"><input type="checkbox" bind:checked={removeKey} disabled={!!key.trim()} />{t('settings.mcp.removeKey')}</label>
      {/if}
    {/if}

    {#if error}
      <p class="error small" role="alert">{error}</p>
      {#if needsApproval}<button type="button" onclick={() => void approve()}>{t('settings.connections.approve', { origin: needsApproval })}</button>{/if}
    {/if}
    <div class="row">
      <button type="button" onclick={onclose}>{t('common.action.cancel')}</button>
      <button type="submit" class="primary" disabled={busy}>{busy ? t('settings.mcp.checking') : t('settings.mcp.save')}</button>
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; padding-bottom: calc(12px + var(--kb, 0px)); }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 100%; overflow-y: auto; display: grid; gap: 10px; margin: 0; box-sizing: border-box; }
  h2 { margin: 0; font-size: var(--text-2xl); }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .warn { color: var(--danger); }
  fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: 6px; min-width: 0; }
  legend { padding: 0; }
  .check { display: flex; gap: 8px; align-items: center; }
  .field { display: grid; gap: 2px; }
  .field input, .field textarea { width: 100%; box-sizing: border-box; }
  textarea { resize: vertical; font-family: var(--mono); }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
</style>
