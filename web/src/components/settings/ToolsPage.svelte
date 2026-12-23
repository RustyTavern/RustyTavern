<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What a model may do while it writes a reply (EXT-03). Each permission
     is its own setting, `tool.<name>`. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Tool, ToolPermission } from '../../lib/api/types';
  import { toolAbout, toolName } from '../../lib/chat/toolCalls';
  import { t } from '../../lib/i18n/index.svelte';
  import Select from '../ui/Select.svelte';

  /** As in `rt-engine/src/tools.rs`. */
  const DEFAULT_ROUNDS = 5;
  const MAX_ROUNDS = 20;

  let tools = $state<Tool[]>([]);
  let error = $state('');

  const options: { value: ToolPermission; label: string }[] = $derived([
    { value: 'off', label: t('settings.tools.off') },
    { value: 'ask', label: t('settings.tools.ask') },
    { value: 'always', label: t('settings.tools.always') },
  ]);

  /** A tool that asks you something needs no leave to ask first. */
  const onOff: { value: ToolPermission; label: string }[] = $derived([
    { value: 'off', label: t('settings.tools.off') },
    { value: 'always', label: t('settings.tools.on') },
  ]);

  // The saved setting, so a change from another tab or a chat shows here.
  function permission(tool: Tool): ToolPermission {
    const v = app.userSettings[`tool.${tool.name}`]?.value;
    if (v !== 'always' && v !== 'ask') return 'off';
    return tool.question ? 'always' : v;
  }

  function setRounds(raw: string) {
    const n = Math.round(Number(raw));
    const v = raw.trim() === '' || !Number.isFinite(n) ? null : Math.min(MAX_ROUNDS, Math.max(1, n));
    void app.setUserSetting('tool_rounds', v);
  }

  onMount(async () => {
    try {
      tools = await http.get<Tool[]>('/api/tools');
    } catch (e) {
      error = errText(e);
    }
  });
</script>

<div class="tools">
  <h1>{t('settings.tools.title')}</h1>
  <p class="muted">{t('settings.tools.intro')}</p>
  {#if error}<p class="error">{error}</p>{/if}
  <ul>
    {#each tools as tool (tool.name)}
      {const name = $derived(toolName(tool.name, tool.label))}
      <li>
        <div class="text">
          <b>{name}</b>
          <span class="muted">{toolAbout(tool.name, tool.description)}</span>
        </div>
        <Select value={permission(tool)} options={tool.question ? onOff : options} label={t('settings.tools.permission', { name })} onchange={(v) => void app.setUserSetting(`tool.${tool.name}`, v)} />
      </li>
    {/each}
  </ul>
  <label>
    {t('settings.tools.rounds')}
    <input type="number" min="1" max={MAX_ROUNDS} step="1" placeholder={String(DEFAULT_ROUNDS)} value={app.userSettings['tool_rounds']?.value ?? ''} onchange={(e) => setRounds(e.currentTarget.value)} />
  </label>
  <p class="muted">{t('settings.tools.roundsAbout')}</p>
</div>

<style>
  .tools { padding: 16px; max-width: 640px; display: grid; gap: 12px; }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 12px; }
  li { display: flex; gap: 12px; align-items: center; justify-content: space-between; }
  .text { display: grid; gap: 2px; min-width: 0; }
  label { display: flex; gap: 8px; align-items: center; }
  input { width: 72px; }
</style>
