<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Tools with what the model may do with each. Every permission is its own
     setting, `tool.<name>`. -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import type { Tool, ToolPermission } from '../../lib/api/types';
  import { toolAbout, toolName } from '../../lib/chat/toolCalls';
  import { t } from '../../lib/i18n/index.svelte';
  import Select from '../ui/Select.svelte';

  interface Props {
    tools: Tool[];
    options: { value: ToolPermission; label: string }[];
  }
  let { tools, options }: Props = $props();

  // The saved setting, so a change from another tab or a chat shows here.
  function permission(tool: Tool): ToolPermission {
    const v = app.userSettings[`tool.${tool.name}`]?.value;
    if (v !== 'always' && v !== 'ask') return 'off';
    return tool.question ? 'always' : v;
  }

  /** A tool that asks you something needs no leave to ask first. */
  const onOff: { value: ToolPermission; label: string }[] = $derived([
    { value: 'off', label: t('settings.tools.off') },
    { value: 'always', label: t('settings.tools.on') },
  ]);
</script>

<ul>
  {#each tools as tool (tool.name)}
    {const name = $derived(toolName(tool.name, tool.label))}
    <li data-setting={`tool.${tool.name}`}>
      <div class="text">
        <b>{name}</b>
        <span class="muted about">{toolAbout(tool.name, tool.description)}</span>
      </div>
      <Select value={permission(tool)} options={tool.question ? onOff : options} label={t('settings.tools.permission', { name })} onchange={(v) => void app.setUserSetting(`tool.${tool.name}`, v)} />
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 12px; }
  li { display: flex; gap: 12px; align-items: center; justify-content: space-between; }
  .text { display: grid; gap: 2px; min-width: 0; overflow-wrap: anywhere; }
  /* A server can describe a tool at any length. */
  .about { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 4; line-clamp: 4; overflow: hidden; }
</style>
