<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What a model may do while it writes a reply (EXT-03): the
     tools it may call, MCP servers that bring more, and skills. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Tool, ToolPermission } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { TOOL_ROUNDS } from '../../lib/settings/stored';
  import McpServers from './McpServers.svelte';
  import Skills from './Skills.svelte';
  import ToolList from './ToolList.svelte';

  /** As in `rt-engine/src/tools.rs`. */
  const MAX_ROUNDS = 20;

  let tools = $state<Tool[]>([]);
  let error = $state('');

  const options: { value: ToolPermission; label: string }[] = $derived([
    { value: 'off', label: t('settings.tools.off') },
    { value: 'ask', label: t('settings.tools.ask') },
    { value: 'always', label: t('settings.tools.always') },
  ]);

  function setRounds(raw: string) {
    const n = Math.round(Number(raw));
    const v = raw.trim() === '' || !Number.isFinite(n) ? null : Math.min(MAX_ROUNDS, Math.max(1, n));
    void app.setUserSetting('tool_rounds', v);
  }

  async function load() {
    try {
      tools = await http.get<Tool[]>('/api/tools');
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }
  onMount(load);
</script>

<div class="tools">
  <h1>{t('settings.index.page.tools')}</h1>
  <p class="muted">{t('settings.tools.intro')}</p>
  {#if error}<p class="error">{error}</p>{/if}
  <ToolList tools={tools.filter((x) => x.server === null)} {options} />
  <label data-setting="tool_rounds">
    {t('settings.tools.rounds')}
    <input type="number" min="1" max={MAX_ROUNDS} step="1" placeholder={String(TOOL_ROUNDS)} value={app.userSettings['tool_rounds']?.value ?? ''} onchange={(e) => setRounds(e.currentTarget.value)} />
  </label>
  <p class="muted">{t('settings.tools.roundsAbout')}</p>
  <McpServers {tools} {options} reload={load} />
  <Skills />
</div>

<style>
  .tools { padding: 16px; padding-bottom: calc(16px + var(--kb)); max-width: 640px; display: grid; gap: 12px; }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
  label { display: flex; gap: 8px; align-items: center; }
  input { width: 72px; }
</style>
